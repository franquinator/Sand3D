# Estado del proyecto

**Fecha:** 2026-12-02  
**Fase actual:** Fase 3 completada. Fase 4 pendiente de inicio.

## 1. Resumen

Sand3D ya tiene el mundo real en memoria (Fase 2) y ahora tiene los dos backends de scheduling de la Fase 3:

- un **scheduler nativo** con hilos de sistema y contador atómico de trabajo, sin locks;
- un **contrato de coordinador WASM** con workers aislados, mensajes estructurados y epochs, sin `SharedArrayBuffer`.

La simulación de arena (autómata, outbox y movimiento de partículas) todavía no existe: el gancho `SandRuntime::tick_with` y el scheduler están listos para conectarse en la Fase 4. El renderer sigue haciendo solo un clear pass.

## 2. Estado por fase

| Fase | Estado | Notas |
| --- | --- | --- |
| 1. Entorno y esqueleto | ✅ Completada | Workspace, renderer bootstrap, demo nativa, entrypoint WASM. |
| 2. `World` y doble buffer | ✅ Completada | SoA, comandos, swap, resincronización selectiva, stats y tests. |
| 3. Checkerboard y schedulers | ✅ Completada | Scheduler nativo, coordinador WASM, tests diferenciales y benchmark. |
| 4. Autómata y comandos | ⏳ Pendiente | Siguiente fase. Reglas de arena y outbox determinista. |
| 5. Render instanciado | ⏳ Pendiente | Caras visibles y cámara. |
| 6. Integración en juego | 🔭 Futura | Incluye el transporte real de Web Workers y el empaquetado web. |

## 3. Qué existe hoy

### `sand3d-core`

- `WorldConfig` con validación de dimensiones, chunk size y volumen.
- Constantes del mundo 128³: 2.097.152 vóxeles, 4096 chunks, 512 vóxeles por chunk.
- `Material` con IDs estables: `Empty = 0`, `Sand = 1`, `Wall = 2`.
- Indexación lineal, de chunk y local, con tests de cobertura.
- Layout canónico de arena (buffers de 12 MiB, colores, metadatos y outboxes).
- `VoxelBuffer`: almacenamiento SoA con seis `Vec<u8>`, accesores tipados y `clear`.
- `ChunkMeta`: 64 B alineado a línea de caché con flags atómicos (`CHUNK_DIRTY`, `CHUNK_ACTIVE`) y generación.
- `World`: doble buffer, swap O(1), acceso seguro, comandos, resincronización selectiva, `tick`/`tick_with`, `TickStats` y escena demo.

### `sand3d-runtime`

- `SandRuntime`: `World` + `CommandQueue`, pausa/reanudación, `tick` y `tick_with`, snapshots y `dirty_chunks()`.
- `WorldCommand` reexportado desde el núcleo; cola FIFO.
- `Phase::{Red, Black}`, `Phase::order(tick, alternate)` y `chunks_for_phase`.
- `ChunkScheduler` con contrato “cada chunk exactamente una vez”.
- `SingleThreadScheduler`: oráculo determinista.
- `NativeScheduler`: backend nativo con `std::thread::scope`, workers configurables y cursor `AtomicUsize` compartido; sin `Mutex`/`RwLock`.
- `WasmCoordinator`: máquina de estados del hilo principal para workers aislados.
- Contrato WASM: `ChunkBatch`, `WorkerCommand::{Run, Shutdown}`, `WorkerEvent::{Done, Failed}`, `CoordinatorStatus`.
- Partición determinista de cada fase en batches contiguos, con epoch monotónico.
- `FrameSnapshot` con `tick`, `front_buffer`, `dirty_chunks` y `active_chunks`.
- Tests de fases, visitas únicas, equivalencia nativo/monohilo, epochs, duplicados, fallos de worker y hook `tick_with`.

### `sand3d-render-wgpu`

- `Renderer` con superficie, device, queue y configuración.
- Manejo de `CurrentSurfaceTexture` y presentación con `Queue::present`.
- `resize`, reconfiguración de superficie y clear pass.
- Sin dependencia de `winit`.

### `sand3d-app`

- Demo nativa con `winit` 0.30 `ApplicationHandler`.
- Mundo demo 128³ creado con `SandRuntime::with_demo_scene` y tickeado cada frame.
- Log de creación del mundo y de la media de tick cada 120 ticks.
- Cierre con `Escape` o botón de cerrar.

### `sand3d-web`

- Entrypoint WASM con `wasm_bindgen(start)`.
- Instalación de `console_error_panic_hook`.
- Stub de `sand3d-app` en WASM.
- Compila para `wasm32-unknown-unknown`.
- El transporte real de Web Workers (`postMessage`/transferables) se conectará junto al build web, en la Fase 6.

## 4. Verificación

Comandos ejecutados en Windows con Rust 1.100.1:

```text
cargo check --workspace --all-targets          ✅
cargo test --workspace                         ✅ 56 tests
cargo clippy --workspace --all-targets -- -D warnings  ✅
cargo fmt --all -- --check                     ✅
cargo check --workspace --target wasm32-unknown-unknown ✅
```

Resultado de tests:

- `sand3d-core`: 32 tests.
- `sand3d-runtime`: 24 tests.
- Total: 56 tests, 0 fallos.

Benchmark de escalado (`scheduler_bench`, Intel i5-7400, 4 núcleos, carga sintética de 1024 operaciones por chunk):

```text
 1 threads:   1253.481 ms total,  12534.8 us/tick
 2 threads:    978.500 ms total,   9785.0 us/tick,  1.28x
 4 threads:    612.891 ms total,   6128.9 us/tick,  2.05x
```

La carga es sintética y no representa el autómata final. La creación de hilos por fase domina con cargas muy pequeñas; con carga realista el backend escala hasta ~2× en 4 núcleos. Un pool persistente queda como optimización medida, no como requisito de corrección (ADR-019).

Prueba de humo nativa de la demo (Fase 2, sin autómata): mundo 128³, 167.936 arena, 80.900 muro, tick medio 23–31 µs.

Toolchain:

```text
rustc 1.100.1
cargo 1.100.1
rustup 1.29.3
targets: x86_64-pc-windows-msvc, wasm32-unknown-unknown
componentes: rustfmt, clippy
```

## 5. Limitaciones conocidas

1. **No hay autómata de arena.** `World::tick` no modifica vóxeles; el gancho `tick_with` espera a la Fase 4.
2. **El scheduler nativo crea hilos por fase.** Es simple y seguro, pero añade overhead por tick; el benchmark lo mide. Un pool persistente es una optimización futura.
3. **El coordinador WASM no tiene transporte todavía.** La máquina de estados y el contrato están probados en host; `postMessage`, transferables y arranque de workers se conectan con el build web en la Fase 6.
4. **Halos WASM de una celda: diseñados, no implementados.** Sin workers reales no hay intercambio de halos que probar.
5. **No hay integración World↔scheduler.** Falta una vista de mundo que reparta escrituras disjuntas por chunk; pertenece a la Fase 4.
6. **El renderer solo limpia la pantalla.** No hay pipeline, meshing, cámara ni instancias.
7. **`active` no se limpia automáticamente.** La Fase 4 debe gestionar la activación.
8. **El almacenamiento SoA usa un `Vec` por campo.** La consolidación en una arena única sigue pendiente (ADR-018).
9. **`layout.rs` es fijo para 128³.** `World` usa un layout derivado de `WorldConfig`.
10. **No hay guardado, carga, replay ni streaming.**
11. **No hay empaquetado web.** `wasm-pack`, `wasm-bindgen-cli` y `trunk` no están instalados.

## 6. Deuda técnica consciente

- `ChunkScheduler::execute` no permite aún una vista mutable disjunta del `World`; el closure solo puede usar estado atómico o compartido de solo lectura. La Fase 4 introducirá la vista de chunks.
- `FrameSnapshot` todavía no identifica la región ni la lista de chunks.
- La resincronización copia filas de 8 vóxeles por campo porque un chunk no es contiguo.
- El pool de hilos nativo no es persistente.
- El coordinador WASM es agnóstico de plataforma y no conoce `web-sys`.
- `World::set` escribe ambos buffers; durante un tick, la simulación debe usar `back_mut()` + `mark_chunk_dirty`.

## 7. Próximos pasos

1. Introducir una vista mutable disjunta por chunk (`ChunkView`/`WorldView`) para que el scheduler escriba el buffer trasero sin locks.
2. Implementar el autómata de arena con gravedad y desplazamiento lateral.
3. Añadir el outbox determinista entre chunks y su drenaje ordenado.
4. Conectar las fases Rojo/Negro al `tick_with` del runtime.
5. Gestionar la activación/desactivación de chunks.
6. Tests de conservación, estabilidad y determinismo con hash.
7. Actualizar la documentación y Memory MCP al cerrar la fase.

## 8. Notas de coherencia

- La decisión vigente es **lock-free práctico** (ADR-002). La restricción original de “sin atómicos” quedó superada.
- El scheduler nativo usa `std::thread::scope` y un `AtomicUsize` como cursor; no hay locks en el dispatch (ADR-019).
- El coordinador WASM respeta ADR-004: workers aislados, mensajes, sin `SharedArrayBuffer`.
- El vocabulario `WorldCommand` vive en `sand3d-core` (ADR-017).
- El almacenamiento SoA por campo es una representación segura equivalente al layout canónico (ADR-018).
- El repositorio Git está inicializado: `dcd92b2` Fase 1, `773241a` Fase 2.
