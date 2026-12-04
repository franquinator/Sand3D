# Arquitectura de Sand3D

Este documento describe la arquitectura vigente del motor. Distingue explícitamente entre lo **implementado** y lo **planificado**, para que la documentación no confunda intención con código existente.

## 1. Principios

1. **El núcleo es simulación pura.** `sand3d-core` no conoce ventanas, GPU, hilos, WASM ni el juego.
2. **El juego habla por comandos.** Nadie muta el mundo desde el hilo de render o de input.
3. **La simulación corre a tick fijo.** El render consume el último snapshot completado.
4. **El renderer es una librería.** `winit` es un cliente de la demo, no una dependencia del renderer.
5. **El mundo inicial es una región.** 128³ es el tamaño de v1, no una constante eterna de la API.
6. **Lock-free práctico.** Sin locks en el camino de vóxeles; atómicos solo para coordinación.
7. **Determinismo primero.** Mismo estado inicial + mismos comandos + mismo orden de fases = mismo resultado.

## 2. Mapa de crates

```text
┌──────────────────────────────────────────────────────────────┐
│ sand3d-core                                                  │
│ config · material · index · layout · voxel · chunk · world    │
│       · simulation                                           │
│ Sin GPU, sin ventana, sin hilos, sin WASM.                   │
└──────────────────────────────┬───────────────────────────────┘
                               │
┌──────────────────────────────▼───────────────────────────────┐
│ sand3d-runtime                                               │
│ SandRuntime · Backend · tick orchestration                 │
│ Phase · ChunkScheduler · NativeScheduler · SingleThread    │
│ WasmCoordinator · CommandQueue · FrameSnapshot              │
│ Única frontera de mutación para el juego.                  │
└───────────────┬──────────────────────────────┬───────────────┘
                │                              │
┌───────────────▼──────────────┐  ┌────────────▼───────────────┐
│ sand3d-render-wgpu           │  │ sand3d-app                 │
│ Renderer · surface · WGPU    │  │ winit + WGPU + demo        │
│ No conoce winit.             │  │ Cliente nativo.            │
└──────────────────────────────┘  └────────────┬───────────────┘
                                               │
                                   ┌───────────▼───────────────┐
                                   │ sand3d-web                │
                                   │ Entrypoint WASM           │
                                   │ Coordinación de workers   │
                                   └───────────────────────────┘
```

Regla de dependencias: las flechas apuntan hacia el núcleo. Ningún crate de simulación depende de un crate de presentación.

## 3. Modelo de datos

### 3.1 Índice canónico

```text
linear_index(x, y, z) = x + y * W + z * W * H
```

Para el mundo por defecto, `W = H = 128`:

```text
linear_index(x, y, z) = x + y * 128 + z * 16384
```

El índice máximo es `2_097_151`, que cabe holgadamente en `u32`. Los helpers de `sand3d-core::index` trabajan con `usize` en la API interna y convierten a `u32` en estructuras compactas cuando hace falta.

### 3.2 Chunks

- Tamaño de chunk: `8 × 8 × 8 = 512` vóxeles.
- Chunks por eje: `128 / 8 = 16`.
- Total: `16³ = 4096` chunks.
- Coordenada de chunk: `cx = x >> 3`, `cy = y >> 3`, `cz = z >> 3`.
- Coordenada local: `lx = x & 7`, etc.
- Índice de chunk: `cx + cy * 16 + cz * 256`.

### 3.3 Arena SoA

El layout canónico reserva dos buffers completos, colores estáticos, metadatos de chunk y outboxes. Todos los offsets están alineados a 64 bytes.

| Región | Offset (bytes) | Tamaño (bytes) | Notas |
| --- | ---: | ---: | --- |
| Buffer frontal | 0 | 12.582.912 | 6 arrays de 2.097.152 B |
| Buffer trasero | 12.582.912 | 12.582.912 | Misma estructura |
| Color estático | 25.165.824 | 8.388.608 | `u32` RGBA8 por vóxel |
| Metadatos de chunk | 33.554.432 | 262.144 | 4096 entradas × 64 B |
| Outboxes | 33.816.576 | 16.252.928 | 4096 × 3.968 B |
| **Total arena** | | **50.069.504** | **~47,75 MiB** |

Reserva WASM: **64 MiB** (`ARENA_RESERVE_BYTES`), para evitar `memory.grow` durante la partida.

Cada buffer frontal/trasero contiene seis arrays de `WORLD_VOLUME` bytes:

| Campo | Offset relativo | Tipo previsto |
| --- | ---: | --- |
| `material` | 0 | `u8` |
| `velocity_x` | 2.097.152 | `i8` o `u8` empaquetado |
| `velocity_y` | 4.194.304 | `i8` o `u8` empaquetado |
| `velocity_z` | 6.291.456 | `i8` o `u8` empaquetado |
| `flags` | 8.388.608 | `u8` |
| `auxiliary` | 10.485.760 | `u8` |

`BufferLayout` calcula estos offsets a partir de una base y `FRONT_LAYOUT`/`BACK_LAYOUT` fijan los valores canónicos. Los tests verifican los números exactos.

> **Representación implementada (Fase 2):** `VoxelBuffer` materializa cada uno de los seis campos como un `Vec<u8>` independiente. Es un equivalente seguro y con la misma indexación que la arena única, pero no comparte una sola asignación. La API pública no expone el allocator, así que la consolidación en una arena contigua única puede hacerse más adelante sin romper a los consumidores (ADR-018). Los offsets de la tabla siguen siendo el objetivo canónico de esa arena.

> **Limitación consciente:** los offsets actuales están calculados para el mundo 128³. `World` usa un `WorldLayout` derivado de `WorldConfig`, pero las constantes canónicas de `layout.rs` siguen siendo del mundo por defecto. Cuando llegue el streaming de regiones, el layout deberá ser dinámico o parametrizado por completo.

### 3.4 Materiales

`Material` es un newtype sobre `u8` con IDs estables y abiertos:

| ID | Material | Comportamiento |
| ---: | --- | --- |
| 0 | `Empty` | Vacío, densidad 0 |
| 1 | `Sand` | Polvo integrado, densidad 100 |
| 2 | `Wall` | Estático integrado, densidad 255 |
| `3..=255` | Personalizados | Definidos por el registro |

Los IDs forman parte del futuro formato de guardado. No se reordenan los
integrados sin una migración versionada. `MaterialRegistry` guarda para cada ID
un `MaterialDefinition` editable:

- `name`: nombre del material.
- `color`: RGBA8 usado por el mesher.
- `density`: `u8`; `0` queda reservado a `Empty`.
- `kernel`: `MovementKernel` 3×3×3 con una prioridad por celda.

Cada celda del kernel vale `0` (desactivada) o `1..=255` (prioridad; los valores
menores se prueban antes). El centro se ignora. El registro precalcula una tabla
fija `[MaterialSim; 256]` con densidad, flags y cuatro rotaciones deterministas
de las celdas activas, ya ordenadas por prioridad. Así el autómata solo recorre
las celdas que el material usa realmente, sin locks ni asignaciones en el hot
loop. El registro es inmutable durante el tick.

Editar el color fuerza un remesh por generación de chunk; editar el kernel o la
densidad despierta los chunks para reevaluarlos. Los presets disponibles son
`powder` (cae y diagonales), `liquid` (además laterales), `gas` (sube y
laterales) y `static_material` (sin movimiento y no desplazable). Un ID sin
definición es inerte, pero su byte se conserva en la arena.

Regla de movimiento: un destino vacío siempre es accesible. Un destino ocupado
solo lo es si es desplazable y la densidad del origen es estrictamente mayor.
El desplazamiento intercambia ambos materiales, por lo que la masa de cada
material se conserva.

## 4. Checkerboard 3D y doble buffer

### 4.1 Fases

Un chunk es **Rojo** si:

```text
(cx + cy + cz) & 1 == 0
```

y **Negro** en caso contrario. Las fases son disjuntas y exhaustivas: 2048 chunks por fase.

Propiedad clave: dos chunks de la misma fase no comparten caras. Por tanto, un chunk puede leer de sus vecinos (que pertenecen a la fase opuesta) sin que otro hilo escriba en ellos durante esa fase.

### 4.2 Tick

El invariante del doble buffer es:

> Al inicio de cada tick, `back` refleja `front` para todos los chunks.

Un tick implementado en `World::tick_with`:

1. Se resincronizan los chunks marcados sucios por el tick anterior (`front` → `back`) y se limpian sus flags.
2. Se aplican los comandos pendientes. Las ediciones se escriben en ambos buffers, de modo que el invariante se conserva aunque el chunk no se simule.
3. Se ejecutan las fases del checkerboard en orden. Cada fase llama a una tarea que lee `front` y devuelve una `ChunkScratch`; `World::apply_moves` fusiona y aplica las intenciones ganadoras al `back` y marca los chunks afectados.
4. Se hace `std::mem::swap(&mut front, &mut back)`. El swap mueve los handles de los `Vec`, no los 12 MiB de payload.
5. Se publican las estadísticas del tick y se incrementa el contador.

`SandRuntime::tick` orquesta pasos 1, 2 y 3 mediante el backend seleccionado. El swap y la publicación siguen perteneciendo a `World`.

Tras el swap, el nuevo `front` contiene el tick completado y el conjunto sucio identifica exactamente los chunks que el renderer debe remeshear. En el siguiente tick, esos chunks se copian de `front` a `back` para restaurar el invariante. El coste de la copia es proporcional a los chunks que cambiaron, no a la arena completa.

### 4.2 Tick en el runtime nativo

`SandRuntime::tick` selecciona el backend (`NativeScheduler` nativo o
`SingleThreadScheduler` en WASM), obtiene la lista de chunks de la fase actual
desde la configuración del mundo y delega en el scheduler. Las fases se ejecutan
en el orden definido por `Phase::order(tick, alternate_phase_order)`.

Cada fase termina con el join implícito del `std::thread::scope` en el backend
nativo o con la barrera implícita del oráculo en el backend monohilo. El runtime
fusiona los `ChunkScratch` devueltos, resuelve conflictos y aplica las victorias.

### 4.3 Resincronización

Implementada en la Fase 2:

- `ChunkMeta` mantiene un flag `CHUNK_DIRTY` (bit 0) y un flag `CHUNK_ACTIVE` (bit 1), ambos en un `AtomicU8`, más una generación `AtomicU32`.
- `World::resync_dirty` recorre los metadatos y copia solo los chunks sucios de `front` a `back`, fila de 8 vóxeles por campo.
- Al terminar, limpia el flag sucio de cada chunk copiado.
- `TickStats` expone `resynced_chunks` y `resynced_bytes` para medir el coste.

Un chunk no contiguo en el layout canónico se copia en 8 × 8 filas de 8 vóxeles por campo. Es correcto y selectivo; una futura arena segmentada o un layout de chunk contiguo puede reducir el número de operaciones.

El flag `active` marca chunks con material potencialmente móvil (cualquier
material con kernel activo). Durante la Fase 4 se mantiene de forma incremental
al editar y se recalculan los flags afectados tras cada fase dentro de
`World::apply_moves`, comprobando el buffer al que apuntaba la simulación
(`back` después de aplicar las intenciones ganadoras). El escaneo usa la misma
regla genérica de kernel y densidad que el autómata, de modo que un chunk con un
intercambio pendiente no se duerme antes de tiempo.

## 5. Outbox determinista

Cada chunk puede intentar mover partículas fuera de sus límites. El outbox registra esas intenciones sin escribir directamente en el chunk vecino.

- Entradas conceptuales: `OUTBOX_ENTRIES_PER_CHUNK = 488`.
  - 6 caras × 64 celdas = 384.
  - 12 aristas × 8 celdas = 96.
  - 8 esquinas × 1 celda = 8.
- Cada entrada conceptual: `u32 target_index` + `u32 source_index` = 8 bytes.
- Contadores: 26 vecinos × `u16` = 52 bytes.
- Stride sin padding: 3.956 bytes.
- Stride alineado a 64 B: **3.968 bytes**.
- Total: `4096 × 3968 = 16.252.928` bytes.

### 5.1 Implementación práctica en la Fase 4

`sand3d-core::simulation` define el contrato que ya se usa:

- `MoveIntent { source, target, material }`.
- `ChunkScratch` con las intenciones generadas por un worker y los chunk ids
  simulados.
- `SimulationStats` con propuestas, aplicaciones y bloqueos.

En lugar de una cola con memoria reservada fija, el worker propietario del chunk
adjunta los movimientos a su propio scratch. Esto preserva el aislamiento sin
locks: cada worker escribe solo en su lista privada.

Tras la barrera de fase, el runtime/núcleo fusiona los scratches, ordena por
`(target, source)` y aplica la intención ganadora. Si la celda destino sigue
ocupada, la intención solo se aplica cuando el material destino es desplazable y
la densidad del origen es estrictamente mayor; en ese caso ambos materiales se
intercambian. En cualquier otro caso la intención se bloquea y la arena
permanece en su fuente.

El layout reservado del outbox fijo queda como representación futura/optimización,
no como frontera del autómata actual.

## 6. Concurrencia

### 6.1 Regla vigente: lock-free práctico

- **Prohibido:** `Mutex`/`RwLock` en datos de vóxeles, en el scheduler caliente o en el camino de render del volumen.
- **Permitido:** atómicos para scheduling, dirty flags, contadores de trabajo y handoff de buffers.
- **Permitido:** barreras de fase entre Rojo y Negro.
- **Prohibido:** mutación directa del mundo desde input/render.

Esta decisión sustituye la restricción original de “sin instrucciones atómicas”. El motivo es práctico: una cola de trabajo con work-stealing y los dirty flags necesitan coordinación de bajo coste. Los atómicos no se usan para representar el estado del vóxel ni para sincronizar lecturas/escrituras del hot loop; para eso están el checkerboard, el doble buffer y las barreras de fase.

### 6.2 Backend nativo

Implementado en la Fase 3 (`NativeScheduler`):

- `std::thread::scope` crea hasta `worker_threads` hilos por fase.
- Todos comparten un único `AtomicUsize` que actúa como cursor de trabajo.
- Cada worker hace `fetch_add(1, Relaxed)` y procesa el chunk si el índice es válido; el reparto es dinámico y se auto-balancea.
- El `scope` espera a todos los hilos al salir: esa es la barrera de fase.
- No hay `Mutex`, `RwLock`, canales ni `Arc`; `task`, `chunks` y el cursor se prestan directamente a los hilos.
- El número de workers se recorta al número de chunks de la fase.

Ventajas: implementación pequeña, segura (sin `unsafe`) y fácil de auditar.  
Coste: crear hilos en cada fase. El benchmark sintético muestra que con cargas pequeñas domina ese coste y con cargas realistas el backend escala hasta ~2× en 4 núcleos. Un pool persistente puede sustituir la implementación interna sin cambiar el trait (ADR-019).

`SingleThreadScheduler` sigue siendo el oráculo determinista contra el que se comparan los backends.

### 6.3 Backend WASM

Restricciones:

- Sin `SharedArrayBuffer`.
- Sin COOP/COEP.
- Workers aislados con `postMessage`.
- Buffers transferibles para evitar copias dobles.

Implementado en la Fase 3 (contrato y máquina de estados, agnósticos de plataforma):

- `WasmCoordinator` vive en el hilo principal.
- `begin_phase` incrementa un epoch y reparte la lista ascendente de chunks de la fase en batches contiguos, uno por worker.
- El coordinador envía `WorkerCommand::Run(ChunkBatch)` y espera `WorkerEvent::Done`.
- Los eventos con epoch o fase antigua se descartan (`CoordinatorStatus::Stale`).
- Un `Done` duplicado no completa la barrera; un `Failed` aborta el epoch.
- Cada `ChunkBatch` lleva `worker`, `epoch`, `phase` y `chunks`; no lleva datos de vóxeles.

El transporte real (`web_sys::Worker`, `postMessage`, transferables y halos de una celda) se conecta en la Fase 6, cuando exista el build web. El estado se prueba en host, sin navegador.

Riesgo principal: el intercambio de halos por mensajes puede dominar el coste. Se medirá al implementar el transporte real. Si es inaceptable, las alternativas son reducir el número de workers, agrandar chunks lógicos o aceptar más latencia entre fases.

## 7. Runtime

### 7.1 Fases

```rust
pub enum Phase { Red, Black }
```

`Phase::of_chunk` calcula la fase por paridad. `chunks_for_phase` devuelve los IDs en orden ascendente para que el scheduler de referencia sea determinista.

### 7.2 Scheduler

```rust
pub trait ChunkScheduler {
    fn execute<F>(&mut self, phase: Phase, chunks: &[u32], task: F) -> Vec<ChunkScratch>
    where
        F: Fn(u32, &mut ChunkScratch) + Sync;
}
```

El contrato exige visitar cada chunk exactamente una vez. La tarea recibe el id
del chunk y un scratch privado del worker actual; puede leer el estado compartido
y proponer movimientos sin escribir vóxeles. Los resultados se devuelven en un
vector de scratches y los fusiona el coordinador principal.

`Phase::order(tick, alternate)` decide el orden Rojo/Negro del tick. Alternar en ticks impares evita que una fase gane siempre los conflictos entre celdas vecinas.

### 7.3 Runtime

`SandRuntime` posee el `World` y la `CommandQueue` y es la frontera normal para el juego:

```rust
pub struct SandRuntime {
    world: World,
    commands: CommandQueue,
    paused: bool,
    last_stats: TickStats,
    backend: Backend,
    scheduler_config: SchedulerConfig,
    phase_chunks: [Vec<u32>; 2],
}
```

Responsabilidades:

- drenar comandos al inicio del tick,
- consumir `Pause`/`Resume` sin aplicarlos al mundo,
- aplicar ediciones aunque la simulación esté en pausa,
- ejecutar `World::tick` o `World::tick_with` cuando no está en pausa,
- exponer `last_stats`, `snapshot()` y `dirty_chunks()`.

`Backend` encapsula el scheduler nativo o el oráculo monohilo. El runtime
almacena también las listas de chunks por fase derivadas de la configuración del
mundo, con lo que los mundos pequeños de test ya no dependen de IDs absolutos de
4096 chunks.

En pausa, el contador de tick no avanza pero las ediciones sí se aplican y se
publican sus estadísticas. `tick_with` recibe el gancho de simulación y es el
punto donde se conecta el scheduler y el autómata.

### 7.4 Comandos

`WorldCommand` es la única vía de mutación externa. El vocabulario vive en `sand3d-core` para que `World` pueda aplicar ediciones headless; `sand3d-runtime` lo reexporta junto a la cola (ADR-017):

- `SetVoxel { x, y, z, material }`
- `Brush { center, radius, material }`
- `Clear`
- `Pause`
- `Resume`

`CommandQueue` es FIFO. El runtime la drena al inicio de un tick. Esto habilita replay, herramientas de edición, scripting y, a futuro, lockstep multijugador.

### 7.5 Snapshots

`FrameSnapshot` describe el frame completado:

```rust
pub struct FrameSnapshot {
    pub tick: u64,
    pub front_buffer: u8,
    pub dirty_chunks: u32,
    pub active_chunks: u32,
}
```

En fases posteriores incluirá el identificador de la región, el rango de buffers válidos y la lista de chunks modificados. El render nunca lee un buffer que la simulación esté escribiendo.

## 8. Renderer

### 8.1 Fase 1

`Renderer` posee:

- `Surface<'static>`,
- `Device`,
- `Queue`,
- `SurfaceConfiguration`,
- color de limpieza,
- flag de reconfiguración.

No posee ventana ni event loop. `Renderer::new` recibe la superficie ya creada, el adapter, el device y el queue. `render()` adquiere el texture actual, ejecuta un clear pass, envía el command buffer y presenta.

La API de WGPU 30 usada es la vigente:

- `Instance::new(InstanceDescriptor)` por valor.
- `CurrentSurfaceTexture` para distinguir `Success`, `Suboptimal`, `Timeout`, `Occluded`, `Outdated`, `Lost` y `Validation`.
- `Queue::present(SurfaceTexture)` para presentar.
- `SurfaceConfiguration::color_space` explícito.

### 8.2 Fase 5: caras visibles instanciadas

Camino principal:

1. Extraer solo caras visibles de chunks modificados.
2. Cachear la malla por chunk.
3. Subir un buffer de instancias por chunk.
4. Dibujar con un draw call por rango de chunk o draw indirecto.
5. Aplicar material y AO desde buffers pequeños.
6. Pasar cámara y luces por uniform buffers.

Formato de instancia previsto (se empaquetará para reducir ancho de banda):

```text
posición (3 × f32) + normal (3 × f32) + color (u32) + AO (u8) + material (u8)
```

Optimizaciones futuras:

- compactación de instancias,
- frustum culling por chunk,
- occlusion culling,
- LOD de render,
- draw indirecto multi-chunk.

El raymarch de la matriz SoA queda como optimización opcional, no como camino principal de v1.

## 9. Integración con el videojuego

El motor se diseña para ser embebido. Las costuras que deben sobrevivir a la demo:

1. **Simulación desacoplada del frame.** Tick fijo; render interpola.
2. **Comandos.** Input, herramientas, scripting y red no tocan la arena.
3. **Renderer como librería.** El juego aporta cámara, luces, postproceso y UI.
4. **Regiones.** 128³ es una región; a futuro habrá streaming, halos y coordenadas globales/locales.
5. **Guardado versionado.** Snapshot, materiales, comandos, configuración y hash de determinismo.
6. **Materiales extensibles.** Tabla de materiales y registro de reglas; kernel especializado para arena.
7. **Headless.** Tests, servidores y benchmarks sin ventana ni GPU.
8. **Presupuestos.** Medir fases, outbox, meshing, upload y draw calls.

## 10. Formato de guardado y replay (diseño)

El formato debe nacer versionado. Contenido mínimo:

```text
header:
  magic, version, world_size, chunk_size, tick, sim_config_hash
materials:
  tabla de IDs y propiedades
world:
  región(es), buffer frontal, metadatos de chunk
commands:
  lista de comandos por tick (para replay)
checksum:
  hash de determinismo
```

No se implementa en v1, pero las estructuras deben permitir serializar sin depender del estado de la GPU.

## 11. Perfilado y presupuestos

Métricas mínimas por fase:

- tiempo de fase Roja y Negra,
- tiempo de drenaje de outboxes,
- tiempo de resincronización de chunks,
- tiempo de meshing,
- bytes subidos a GPU,
- draw calls,
- memoria de arena y buffers GPU.

Primer benchmark del scheduler (`scheduler_bench`, i5-7400 de 4 núcleos, 1024 operaciones sintéticas por chunk):

```text
 1 thread:  12534.8 us/tick
 2 threads:  9785.0 us/tick   1.28x
 4 threads:  6128.9 us/tick   2.05x
```

Benchmark del autómata sobre la escena demo determinista (`simulation_bench`, 120 ticks, mundo 128³):

```text
 1 thread:  4278.2 us/tick
 2 threads:  4114.1 us/tick
 4 threads:  3864.0 us/tick
```

Tras generalizar el autómata a kernels 3×3×3, la medición en la misma máquina se
mantiene dentro del ruido del benchmark (mejor caso ≈6,2 ms/tick con 4 hilos
frente a ≈6,0 ms/tick del kernel específico anterior). La tabla compacta
`[MaterialSim; 256]`, los offsets lineales precalculados y el atajo de material
idéntico permiten conservar el rendimiento sin duplicar un fast path de arena
(ADR-014).

El backend nativo se mantiene por debajo del presupuesto de 16.6 ms/tick en el escenario medido.

El juego podrá bajar frecuencia de simulación, reducir la región activa o ampliar el radio de dirty chunks según el presupuesto.

## 12. Riesgos abiertos

| Riesgo | Mitigación |
| --- | --- |
| Halos WASM por mensajes lentos | Medir en Fase 3; ajustar partición y tamaño de halo. |
| WebGPU no disponible en el navegador | Exigir WebGPU o diseñar un fallback separado; no mezclarlo con el núcleo. |
| Muchos draw calls por chunk | Compactar instancias o pasar a draw indirecto en Fase 5. |
| La demo contamina el núcleo | Separación estricta de crates y revisión de dependencias. |
| Layout fijo 128³ | Parametrizar el layout antes del streaming de regiones. |
| Outbox no determinista | Orden de drenaje fijado y tests de escenarios con colisiones. |
| Falta de benchmarks tempranos | Añadir medición desde Fase 2, no al final. |
