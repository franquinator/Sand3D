# Registro de Decisiones de Arquitectura (ADR)

Cada decisión indica contexto, decisión, consecuencias y estado. Las decisiones superadas se conservan para entender por qué el diseño cambió.

---

## ADR-001 — Backend gráfico: WGPU + winit

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

Se evaluaron Macroquad y WGPU. El motor debe ser una librería integrable en un videojuego, con control del render graph, instancing y soporte nativo/web.

### Decisión

Usar **WGPU** como API gráfica y **winit** como cliente de ventana de la demo. Macroquad queda descartado.

### Consecuencias

- El renderer puede vivir dentro de un render graph ajeno.
- La demo no contamina el núcleo.
- Hay que gestionar superficie, adapter, device, queue y ciclo de vida de la swap chain.
- Las versiones de WGPU/winit se fijan y se verifican contra su código fuente.

---

## ADR-002 — Lock-free práctico

**Fecha:** 2026-12-02  
**Estado:** Aceptada. Sustituye a ADR-003.

### Contexto

La restricción inicial prohibía todo tipo de atómicos. En la práctica, un scheduler con work-stealing, dirty flags y handoff de buffers necesita coordinación de bajo coste. Prohibir los atómicos empuja a diseños más frágiles o a locks disfrazados.

### Decisión

Adoptar **lock-free práctico**:

- Prohibidos `Mutex` y `RwLock` en datos de vóxeles y en el hot loop.
- Permitidos atómicos para scheduling, dirty flags, contadores y handoff.
- Permitidas barreras de fase.
- Prohibida la mutación directa del mundo desde input/render.

### Consecuencias

- El estado del vóxel sigue siendo dato plano, no atómico.
- El checkerboard y el doble buffer garantizan la ausencia de carreras de datos.
- Los atómicos se auditan: no deben aparecer en el camino de lectura/escritura de vóxeles.
- `clippy.toml` prohíbe `Mutex`/`RwLock`; los atómicos se revisan en code review.

---

## ADR-003 — Restricción original “sin instrucciones atómicas”

**Fecha:** 2026-12-02  
**Estado:** Superada por ADR-002

### Contexto

La primera versión del skill de arquitectura prohibía `std::sync::atomic` por completo.

### Decisión original

No usar atómicos de hardware ni locks.

### Motivo del cambio

La prohibición total impedía coordinar workers y dirty flags sin recurrir a estructuras bloqueantes o a sondeos costosos. ADR-002 conserva la parte importante —sin locks en los datos de vóxeles— y permite atómicos solo para coordinación.

---

## ADR-004 — WASM con workers aislados y mensajes

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

El objetivo es funcionar en navegadores sin exigir `SharedArrayBuffer`, COOP/COEP ni permisos especiales.

### Decisión

Usar **Web Workers aislados** con `postMessage` y buffers transferibles. Sin memoria compartida.

### Consecuencias

- El hilo principal coordina fases y espera mensajes `done`.
- Cada worker posee sus chunks y un halo de una celda.
- Los halos se intercambian por mensajes.
- El coste de serialización/transferencia es el principal riesgo de rendimiento.
- No se puede usar la misma implementación de scheduler nativo.

---

## ADR-005 — SoA lineal con índice canónico

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

El acceso a vóxeles debe ser predecible, vectorizable y compatible con una arena contigua.

### Decisión

Cada campo vive en un array plano. El índice canónico es:

```text
x + y * W + z * W * H
```

### Consecuencias

- Memoria contigua y accesos cache-friendly.
- El layout se puede documentar byte a byte.
- Cambiar de tamaño de mundo exige parametrizar los offsets.
- Los campos auxiliares deben justificar su coste en ancho de banda.

---

## ADR-006 — Chunks de 8³ y Spatial Checkerboard 3D

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

Se necesita paralelismo sin locks y sin que dos hilos escriban en celdas vecinas.

### Decisión

Dividir el mundo en chunks de `8 × 8 × 8`. Un chunk es Rojo si `(cx + cy + cz) & 1 == 0`; Negro en caso contrario. Procesar Rojo y Negro en fases separadas.

### Consecuencias

- 4096 chunks, 2048 por fase.
- Chunks de la misma fase no comparten caras.
- Los bordes se resuelven con outbox/halos.
- El tamaño 8³ es un compromiso entre overhead y localidad; se puede ajustar con benchmark.

---

## ADR-007 — Doble buffer con swap

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

Una partícula debe leer un estado consistente mientras otras escriben el siguiente.

### Decisión

Leer de `front`, escribir en `back`, y hacer `std::mem::swap` al final del tick.

### Consecuencias

- No hay lecturas de estado a medio escribir.
- El swap es O(1) en estructuras, no una copia de la arena.
- Hay que resincronizar chunks no modificados.
- El snapshot de render debe apuntar al buffer completado, no al que se está escribiendo.

---

## ADR-008 — Outbox determinista

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

Las partículas pueden cruzar límites de chunk. Escribir directamente en el vecino rompería el aislamiento de fases.

### Decisión

Cada chunk emite intenciones a un outbox segmentado por los 26 vecinos. El runtime las drena en orden determinista.

### Consecuencias

- 488 entradas máximo por chunk, 3.968 B de stride alineado.
- El orden de drenaje y la resolución de colisiones deben ser deterministas.
- Hay que probar escenarios con múltiples intenciones a la misma celda.

---

## ADR-009 — Comandos como única vía de mutación externa

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

Input, herramientas, scripting y red necesitan editar el mundo sin romper el tick ni el determinismo.

### Decisión

Toda mutación externa pasa por `CommandQueue`. El runtime drena comandos al inicio de un tick.

### Consecuencias

- Replay y lockstep son posibles.
- El hilo de render nunca toca la arena.
- Los comandos deben ser serializables.
- La cola introduce un frame de latencia si el juego no la drena a tiempo.

---

## ADR-010 — Renderer como librería, no como aplicación

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

El juego tendrá su propia cámara, luces, postproceso y UI.

### Decisión

`sand3d-render-wgpu` no conoce `winit`. Recibe superficie/device/queue ya creados y dibuja el volumen dentro de un pass.

### Consecuencias

- La demo es un cliente más.
- El juego puede integrar el renderer en su render graph.
- El renderer no debe asumir un formato de swap chain ni un event loop concretos.

---

## ADR-011 — Instancing de caras visibles

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

Subir la matriz SoA completa a la GPU es caro y difícil de integrar. El raymarch exige más infraestructura y limita el estilo visual.

### Decisión

Renderizar caras visibles con instancing. Cachear mallas por chunk y regenerar solo chunks sucios. El raymarch queda como optimización futura opcional.

### Consecuencias

- El render es compatible con materiales, AO y estilos de juego.
- Hay que gestionar buffers de instancias y draw calls.
- Muchos chunks visibles pueden exigir compactación o draw indirecto.

---

## ADR-012 — El mundo 128³ es una región

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

El videojuego probablemente necesitará mundos más grandes que 128³.

### Decisión

Tratar 128³ como una **región**. La API no debe asumir una única región permanente.

### Consecuencias

- A futuro: streaming, halos entre regiones, coordenadas globales/locales y LOD.
- El layout fijo actual deberá parametrizarse.
- Los snapshots deben identificar la región.

---

## ADR-013 — Guardado, carga y replay versionados

**Fecha:** 2026-12-02  
**Estado:** Aceptada (diseño; implementación futura)

### Contexto

Los saves, replays y tests de regresión necesitan un formato estable.

### Decisión

Diseñar el formato desde el principio con:

- magic y versión,
- tamaño de mundo y chunk,
- tabla de materiales,
- snapshot del mundo,
- comandos por tick,
- configuración de simulación,
- hash de determinismo.

### Consecuencias

- Se pueden validar saves y replays sin GPU.
- Los cambios de materiales requieren migración.
- El hash debe ser estable entre plataformas.

---

## ADR-014 — IDs de material estables y registro de reglas

**Fecha:** 2026-12-02  
**Actualizada:** 2026-12-04  
**Estado:** Aceptada

### Contexto

El motor no debe llenarse de `if material == SAND`. Los materiales son datos
editables (kernel, color y densidad), no variantes cerradas del código.

### Decisión

Mantener IDs numéricos estables y abiertos: `0..=2` para los integrados y
`3..=255` para materiales personalizados. `MaterialRegistry` almacena las
definiciones y precalcula una tabla fija de simulación por ID con el kernel
3×3×3, sus prioridades y cuatro rotaciones deterministas.

El autómata es genérico para todos los materiales, incluida la arena: no hay un
fast path específico de `Sand`. Para que el coste siga siendo bajo, la tabla de
simulación es compacta, las celdas se recorren en orden de prioridad y el hot
loop usa offsets lineales precalculados. Un material sin kernel es estático y no
desplazable.

### Consecuencias

- Modding y saves más sencillos: crear, editar y borrar materiales sin tocar el
  autómata.
- Regla única de movimiento: destino vacío o material desplazable con densidad
  estrictamente menor; el intercambio conserva la masa.
- El hot loop sigue siendo rápido sin duplicar lógica por material.
- Añadir un preset o cambiar la regla exige tests de kernel, densidad,
  conservación, determinismo y persistencia al redimensionar/recargar.

---

## ADR-015 — Runtime headless y demo como cliente

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

Tests, servidores y benchmarks no deben depender de una ventana ni de GPU.

### Decisión

La simulación y el runtime deben poder ejecutarse sin `winit` ni WGPU. La demo es un cliente opcional.

### Consecuencias

- Tests de determinismo más rápidos y fiables.
- Posibilidad de servidor dedicado.
- La lógica de presentación no puede filtrarse al núcleo.

---

## ADR-016 — Versiones fijadas y verificación contra el código fuente

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

WGPU 30 y winit 0.30 tienen APIs que cambian con frecuencia. Una firma mal asumida bloquea el workspace.

### Decisión

Fijar versiones en el workspace y verificar las firmas críticas contra el código fuente descargado por Cargo.

Versiones actuales:

- `wgpu = 30.0.2`
- `winit = 0.30.13`
- `pollster = 1.0.3`
- `bytemuck = 1.25.2`
- `wasm-bindgen = 0.2.130`
- `web-sys = 0.3.107`

### Consecuencias

- Builds reproducibles.
- Las actualizaciones se hacen de forma deliberada, no automática.
- Hay que revisar changelogs al actualizar.

---

## ADR-017 — El vocabulario de comandos vive en el núcleo

**Fecha:** 2026-12-02  
**Estado:** Aceptada

### Contexto

En la Fase 1, `WorldCommand` vivía en `sand3d-runtime`. La Fase 2 introduce `World`, que debe poder aplicar ediciones sin depender del runtime ni invertir la dirección de dependencias.

### Decisión

Mover el enum `WorldCommand` a `sand3d-core`. `sand3d-runtime` mantiene la `CommandQueue` y reexporta el vocabulario para que el juego siga teniendo un único punto de entrada.

### Consecuencias

- `World::apply_command` funciona headless, sin scheduler ni presentación.
- La cola sigue siendo responsabilidad del runtime.
- `sand3d-core` no gana dependencias de concurrencia ni de ventana.
- El juego puede importar el comandos desde `sand3d_runtime` sin cambios.

---

## ADR-018 — Almacenamiento SoA por campo y consolidación futura en arena única

**Fecha:** 2026-12-02  
**Estado:** Aceptada (representación); consolidación futura

### Contexto

El layout canónico describe una arena única con offsets fijos y alineados a 64 bytes. Implementar esa arena directamente en la Fase 2 exige gestión manual de memoria, `unsafe` y un allocator propio, lo que añade riesgo antes de tener la simulación.

### Decisión

Representar cada buffer frontal/trasero como un `VoxelBuffer` con seis `Vec<u8>` independientes, uno por campo. Mantener el índice canónico `x + y * W + z * W * H` y todos los accesores tipados. No exponer el allocator en la API pública.

### Consecuencias

- Implementación segura, sin `unsafe`, y con tests de límites.
- El rendimiento es suficiente para validar el ciclo de doble buffer (~23–31 µs por tick en la demo).
- La copia de chunks no puede ser un `memcpy` contiguo porque un chunk no es contiguo en el layout; se copia por filas de 8 vóxeles.
- La consolidación en una arena única (o en chunks contiguos) queda como optimización posterior sin romper la API.
- Los offsets de `layout.rs` siguen siendo el contrato canónico de la futura arena.

---

## ADR-019 — Scheduler nativo con scoped threads y cursor atómico

**Fecha:** 2026-12-02  
**Estado:** Aceptada (primera implementación; pool persistente futuro)

### Contexto

La Fase 3 necesita un backend nativo que ejecute las fases Rojo/Negro en paralelo, sin `Mutex`/`RwLock` y sin introducir `unsafe` antes de tener el autómata. También necesita una barrera de fase fiable y un oráculo monohilo para tests diferenciales.

### Decisión

Implementar `NativeScheduler` con `std::thread::scope`:

- se crean hasta `worker_threads` hilos por llamada de fase;
- todos comparten un cursor `AtomicUsize`;
- cada worker toma el siguiente índice con `fetch_add` y ejecuta la tarea si sigue en rango;
- el `scope` espera la finalización de todos los hilos y actúa como barrera;
- el número de workers se recorta al número de chunks.

### Consecuencias

- No hay locks, canales ni `Arc` en el dispatch.
- No se usa `unsafe`: los hilos prestan `task`, `chunks` y el cursor.
- La corrección no depende de que cada worker reciba un lote fijo.
- El coste de crear hilos por fase es real. El benchmark sintético lo hace visible; con carga pequeña domina y con carga realista el escalado es ~2× en 4 núcleos.
- Un pool persistente con hilos park/unpark puede sustituir la implementación interna sin cambiar `ChunkScheduler` ni el contrato de determinismo.
- Si el perfil muestra que la creación de hilos es el cuello de botella, se abordará como optimización medida, no como rediseño.

---

## ADR-020 — Outbox por worker con scratch y fusión determinista

**Fecha:** 2026-12-02
**Estado:** Aceptada

### Contexto

La Fase 3 dejó un scheduler que delega en una tarea por chunk. La Fase 4 necesita que
esos workers propongan movimientos sin escribir vóxeles compartidos y sin
introducir `Mutex`/`RwLock`. Al mismo tiempo, el diseño original contemplaba un
outbox con memoria reservada fija.

### Decisión

Implementar el outbox práctico con `ChunkScratch` por worker:

- un worker recibe un scratch privado;
- `World::simulate_chunk` lee el `front` y appende `MoveIntent`;
- el scratch registra además los chunk ids simulados;
- tras la barrera de fase, el runtime/núcleo fusiona los scratches;
- las intenciones se ordenan por `(target, source)`;
- la fuente con índice más bajo gana un destino en conflicto;
- si el destino ya está ocupado, la intención se bloquea.

El trait `ChunkScheduler::execute` ahora devuelve `Vec<ChunkScratch>`, de modo que
cada worker conserva su lista de forma independiente.

### Consecuencias

- No hay escritura concurrente en vóxeles ni locks en el outbox.
- La fusión y resolución son deterministas y no dependen del reparto de chunks.
- La memoria del scratch es dinámica y no consume la capacidad reservada para un
  outbox fijo en la arena canónica.
- La lógica de activación se recalcula sobre el estado al que apunta la simulación
  (`back`) después de aplicar las intenciones.
- El coste actual de fusionar y ordenar por tick debe medirse con
  `simulation_bench`; si domina, se optimizará sin cambiar la semántica.
- El coordinador WASM futuro podrá mapear un batch a un scratch por worker sin
  cambiar el contrato lógico.

## ADR-021 — Render instanciado de caras visibles

**Fecha:** 2026-12-02
**Estado:** Aceptada

### Contexto
La Fase 5 necesita visualizar el volumen 128³ sin subir el buffer completo a GPU ni usar raymarching complejo. Se requiere integración con el runtime y con la demo.

### Decisión
Usar instancing WGPU de caras visibles: extraer caras expuestas por vecino vacío, cachear mallas por chunk según generación, subir un buffer de instancias (GPUFace) y dibujar con un pipeline WGPU. Cámara orbital en la demo.

### Consecuencias
- Solo se dibujan caras visibles; el coste de meshing se limita a chunks sucios (por generación).
- Upload puede optimizarse más adelante con buffers por chunk o draw indirecto.
- El renderer depende de sand3d-core para acceder al World en render_world.

---

## ADR-022 — Autómata genérico por kernel 3×3×3 y densidad

**Fecha:** 2026-12-04  
**Estado:** Aceptada

### Contexto

Añadir fluidos y materiales personalizados sin multiplicar ramas por material ni
duplicar un fast path de arena. El usuario prioriza que el cambio afecte lo
menos posible al rendimiento.

### Decisión

Usar un único autómata genérico:

- Cada material define un kernel 3×3×3 con prioridad por celda (`0` desactivada,
  `1..=255`; menor se intenta antes).
- El registro precalcula las celdas activas ordenadas y cuatro rotaciones
  deterministas en una tabla fija indexada por el byte de material.
- La tabla se mantiene compacta (una entrada ≈2 líneas de caché) y el bucle usa
  offsets lineales precalculados con un camino rápido para vóxeles interiores.
- Un destino vacío es accesible; uno ocupado solo si es desplazable y la densidad
  del origen es estrictamente mayor. El intercambio conserva la masa.
- No hay fast path específico de `Sand`.

### Consecuencias

- La semántica es la misma para integrados y personalizados; añadir un material
  es configuración, no código nuevo en el autómata.
- Un kernel o densidad mal elegidos pueden dejar un material inerte; los tests
  cubren polvo, líquido, gas, estático, igual densidad y pared no desplazable.
- El benchmark del autómata se mantiene en el mismo orden de magnitud que el
  kernel específico anterior.
- La rotación por prioridad conserva el orden histórico de diagonales de arena y
  evita sesgos direccionales.
