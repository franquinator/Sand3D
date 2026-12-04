# Estado del proyecto

**Fecha:** 2026-12-04  
**Fase actual:** Fase 5 completada. Fase 6 pendiente.

## 1. Resumen

Sand3D ya tiene el mundo real en memoria (Fase 2), el checkerboard y los
schedulers (Fase 3), el autómata de arena con outbox determinista (Fase 4), y
ahora **render instanciado de caras visibles con cámara en primera persona** (Fase 5):

- Un mundo headless con doble buffer, SoA, comandos y chunks de 8³.
- Autómata determinista con gravedad y cuatro diagonales laterales.
- Outbox por worker mediante `ChunkScratch` y `MoveIntent`.
- Fusión determinista por `(target, source)` y aplicación a un tick.
- Backend nativo con fases Rojo/Negro, backend monohilo para WASM y oráculo en tests.
- Integración completa con `SandRuntime::tick` en el runtime.
- Renderer WGPU con pipeline instanciado, depth buffer, cámara orbital y cache de meshing por chunk.
- Demo nativa que simula a 60 Hz fijos y renderiza la arena visible.

## 2. Estado por fase

| Fase | Estado | Notas |
| --- | --- | --- |
| 1. Entorno y esqueleto | ✅ Completada | Workspace, renderer bootstrap, demo nativa, entrypoint WASM. |
| 2. `World` y doble buffer | ✅ Completada | SoA, comandos, swap, resincronización selectiva, stats y tests. |
| 3. Checkerboard y schedulers | ✅ Completada | Scheduler nativo, coordinador WASM, tests diferenciales y benchmark. |
| 4. Autómata y outbox | ✅ Completada | Autómata, scratch/outbox, fusión determinista, runtime integrado, tests. |
| 5. Render instanciado | ✅ Completada | Caras visibles, instancing WGPU, cámara orbital, demo interactiva. |
| 6. Integración en juego | ⏳ Futura | Web Worker real, streaming, save/load, replay y FFI. |

## 3. Qué existe hoy

### `sand3d-core`

- `WorldConfig` con validación de dimensiones, chunk size y volumen.
- Constantes del mundo 128³: 2.097.152 vóxeles, 4096 chunks, 512 vóxeles por chunk.
- `Material` como newtype `u8` con IDs estables y abiertos: `Empty = 0`,
  `Sand = 1`, `Wall = 2` y `3..=255` para materiales personalizados.
- `MaterialRegistry` con definiciones editables (nombre, color RGBA8, densidad y
  kernel 3×3×3) y tabla fija de simulación precalculada por ID.
- Presets de movimiento `powder`, `liquid`, `gas` y `static_material`; prioridad
  por celda (`0` desactivada, `1..=255`) y cuatro rotaciones deterministas.
- API de materiales en `World`: crear, actualizar y eliminar. El borrado limpia
  los vóxeles de ambos buffers; el cambio de color fuerza remesh y el de
  kernel/densidad despierta chunks.
- Regla de movimiento genérica con densidad: destino vacío o material desplazable
  estrictamente menos denso; el intercambio conserva la masa.
- Indexación lineal, de chunk y local, con tests de cobertura.
- Layout canónico de arena y `VoxelBuffer` SoA con seis campos.
- `ChunkMeta`: metadatos por línea de caché con flags atómicos y generación.
- `World`: doble buffer, swap O(1), comandos, resincronización selectiva,
  `TickStats`, chunk helpers configurables y escena demo.
- `simulation`: `MoveIntent`, `ChunkScratch` y `SimulationStats`.
- Autómata: kernel genérico 3×3×3 con prioridad y rotación por tick, regla de
  densidad, conflicto determinista y aplicación a un tick.
- Hash estable de contenido para pruebas de determinismo.
- Tests de polvo, líquido, gas, material estático, igual densidad, pared no
  desplazable, conservación, borrado, resize, color y determinismo 1/4 workers.

### `sand3d-runtime`

- `SandRuntime`: `World` + `CommandQueue`, pausa/reanudación, `tick`,
  `tick_static`, `tick_with`, snapshots y estadísticas.
- Backend seleccionado: `NativeScheduler` en nativo y `SingleThreadScheduler`
  en WASM hasta conectar el transporte real.
- `Backend` interno que delega en el scheduler seleccionado.
- La fase Roja y la Negra se ejecutan en orden dentro del tick, se fusionan las
  `ChunkScratch` de cada worker y se aplican las intenciones ganadoras.
- `Phase`, `Phase::order`, `chunks_for_phase` y helpers configurables de mundo.
- `NativeScheduler`, `SingleThreadScheduler`, `ChunkScheduler`.
- `WasmCoordinator`, `ChunkBatch`, `WorkerCommand`, `WorkerEvent`,
  `CoordinatorStatus`.
- `CommandQueue` FIFO y `WorldCommand` reexportado desde el núcleo.
- API de materiales delegada al `World`: `materials`, `create_material`,
  `update_material`, `remove_material` y `reload_demo_scene`, que reconstruye la
  demo conservando el registro.

### `sand3d-render-wgpu`

- `Renderer` con superficie, device, queue y configuración.
- Pipeline instanciado de caras visibles (6 vértices por instancia, sin vertex buffer).
- Buffer uniforme de cámara y storage buffer de caras por instancia.
- Depth buffer `Depth32Float` y culling de caras traseras.
- Cache de meshing por chunk: solo se reconstruyen chunks cuya generación cambió.
- Extracción de caras visibles por vecino vacío y AO simple por esquina.
- Color plano por material leído de `World::material_color`, también para IDs
  personalizados.
- `Camera`, `Face` y `RenderStats` públicos.
- `render_world()` para dibujar el `World`; `render()` se mantiene como clear pass.

### `sand3d-app`

- Demo nativa con `winit` 0.30 y WGPU 30.
- Crea un mundo demo 128³.
- Avanza la simulación con un acumulador fijo a 60 Hz.
- Cámara primera persona con pointer lock: WASD mover, Space subir, Shift bajar, mouse mira, clic izq. rompe, clic der. coloca el material activo (brush).
- `M` alterna modo brocha y modo material; en modo material `1..9` eligen un material registrado y en modo brocha `1..9` ajustan el radio. El título de la ventana muestra modo y material.
- La escena demo registra un material por cada preset de kernel: arena (polvo), muro (estático), grava (polvo denso), agua (líquido) y humo (gas). Los slots `1..5` siguen el orden de identificador.
- Renderiza el mundo mediante `Renderer::render_world`.
- Registra media de tick, chunks simulados y contadores de movimiento cada 120 ticks.

### `sand3d-web`

- Entrypoint WASM con `wasm_bindgen(start)`.
- Instalación de `console_error_panic_hook`.
- Stub del app en WASM.
- Compila para `wasm32-unknown-unknown`.
- El transporte real de Web Workers se conecta en la Fase 6.

## 4. Verificación

Comandos ejecutados en Windows con Rust 1.100.1:

```text
cargo check --workspace --all-targets          ✅
cargo test --workspace                         ✅
cargo clippy --workspace --all-targets -- -D warnings  ✅
cargo fmt --all -- --check                     ✅
cargo check --workspace --target wasm32-unknown-unknown ✅
```

## 5. Limitaciones conocidas

1. El autómata ya soporta polvo, líquidos, gases y materiales estáticos, pero no
   hay UI de inventario ni paleta visual: la selección es por teclas (`M` y
   `1..9`) sobre los materiales registrados.
2. El registro de materiales aún no se serializa en saves/replay.
3. El outbox práctico usa `Vec<MoveIntent>` por worker; el layout reservado del
   outbox fijo en la arena es una representación futura/optimización.
4. El scheduler nativo crea hilos por fase; el pool persistente es futuro.
5. El coordinador WASM no tiene transporte real de workers.
6. No hay halos WASM de una celda.
7. El meshing genera todas las caras visibles por chunk sucio; no hay greedy meshing
   ni compactación por draw indirecto.
8. No hay frustum culling por chunk ni LOD.
9. El sueño de chunks es conservador (material movible + vecinos); puede refinarse con heurísticas más finas.
10. SoA con un `Vec` por campo; la arena única está pendiente.
11. `layout.rs` es fijo para 128³.
12. No hay guardado, carga, replay ni streaming.
13. No hay empaquetado web interactivo completo.

## 6. Deuda técnica consciente

- `ChunkScheduler` devuelve `Vec<ChunkScratch>`; falta una vista mutable
  disjunta si en el futuro se mueve la escritura al worker.
- `FrameSnapshot` no identifica región ni lista completa de chunks.
- La resincronización copia filas de 8 vóxeles por campo.
- El pool de hilos nativo no es persistente.
- El coordinador WASM es agnóstico de plataforma.
- `World::set` escribe ambos buffers.
- El outbox implementado aún no consume memoria reservada del layout canónico.
- El renderer concatena caras CPU-side por frame; para muchas caras sucias convendría
  un esquema de buffers por chunk o draw indirecto.

## 7. Próximos pasos

1. Optimizar meshing/upload con buffers por chunk o draw indirecto si el perfil lo exige.
2. Añadir frustum culling por chunk.
3. Conectar el transporte real de Web Workers.
4. Refinar sleep/activación por vecindario con métricas y casos borde.
5. Añadir save/load versionado y replay.
6. Optimizar el scheduler nativo con pool persistente si el perfil lo requiere.
7. Preparar integración de juego: API estable, regiones y streaming.
