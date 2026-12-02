# Estado del proyecto

**Fecha:** 2026-12-02  
**Fase actual:** Fase 4 completada. Fase 5 pendiente de inicio.

## 1. Resumen

Sand3D ya tiene el mundo real en memoria (Fase 2), el checkerboard y los
schedulers (Fase 3), y ahora **también tiene el autómata de arena, el outbox
determinista y el ciclo completo de ticks** (Fase 4):

- Un mundo headless con doble buffer, SoA, comandos y chunks de 8³.
- Autómata determinista con gravedad y cuatro diagonales laterales.
- Outbox por worker mediante `ChunkScratch` y `MoveIntent`.
- Fusión determinista por `(target, source)` y aplicación a un tick.
- Backend nativo con fases Rojo/Negro, backend monohilo para WASM y oráculo en tests.
- Integración completa con `SandRuntime::tick` en el runtime.

El renderer todavía solo hace un clear pass; el meshing instanciado llega en la
Fase 5.

## 2. Estado por fase

| Fase | Estado | Notas |
| --- | --- | --- |
| 1. Entorno y esqueleto | ✅ Completada | Workspace, renderer bootstrap, demo nativa, entrypoint WASM. |
| 2. `World` y doble buffer | ✅ Completada | SoA, comandos, swap, resincronización selectiva, stats y tests. |
| 3. Checkerboard y schedulers | ✅ Completada | Scheduler nativo, coordinador WASM, tests diferenciales y benchmark. |
| 4. Autómata y outbox | ✅ Completada | Autómata, scratch/outbox, fusión determinista, runtime integrado, tests. |
| 5. Render instanciado | ⏳ Pendiente | Caras visibles, cámara y demo interactiva. |
| 6. Integración en juego | 🔭 Futura | Web Worker real, streaming, save/load, replay y FFI. |

## 3. Qué existe hoy

### `sand3d-core`

- `WorldConfig` con validación de dimensiones, chunk size y volumen.
- Constantes del mundo 128³: 2.097.152 vóxeles, 4096 chunks, 512 vóxeles por chunk.
- `Material` con IDs estables: `Empty = 0`, `Sand = 1`, `Wall = 2`.
- Indexación lineal, de chunk y local, con tests de cobertura.
- Layout canónico de arena y `VoxelBuffer` SoA con seis campos.
- `ChunkMeta`: metadatos por línea de caché con flags atómicos y generación.
- `World`: doble buffer, swap O(1), comandos, resincronización selectiva,
  `TickStats`, chunk helpers configurables y escena demo.
- `simulation`: `MoveIntent`, `ChunkScratch` y `SimulationStats`.
- Autómata: gravedad, cuatro diagonales laterales rotadas por tick, conflicto
  determinista y aplicación a un tick.
- Hash estable de contenido para pruebas de determinismo.

### `sand3d-runtime`

- `SandRuntime`: `World` + `CommandQueue`, pausa/reanudación, `tick`,
  `tick_static`, `tick_with`, snapshots y estadísticas.
- Backend seleccionado: `NativeScheduler` en nativo y `SingleThreadScheduler`
  en WASM hasta conectar el transporte real.
- `Backend` interno que delega en el scheduler seleccionado.
- La fase Roja y la Negro se ejecutan en orden dentro del tick, se fusionan las
  `ChunkScratch` de cada worker y se aplican las intenciones ganadoras.
- `Phase`, `Phase::order`, `chunks_for_phase` y helpers configurables de mundo.
- `NativeScheduler`, `SingleThreadScheduler`, `ChunkScheduler`.
- `WasmCoordinator`, `ChunkBatch`, `WorkerCommand`, `WorkerEvent`,
  `CoordinatorStatus`.
- `CommandQueue` FIFO y `WorldCommand` reexportado desde el núcleo.

### `sand3d-render-wgpu`

- `Renderer` con superficie, device, queue y configuración.
- Manejo de `CurrentSurfaceTexture` y presentación con `Queue::present`.
- `resize`, reconfiguración de superficie y clear pass.
- Sin dependencia de `winit`.

### `sand3d-app`

- Demo nativa con `winit` 0.30 y WGPU 30.
- Crea un mundo demo 128³.
- Avanza la simulación con un acumulador fijo a 60 Hz.
- Registra media de tick, chunks simulados y contadores de movimiento cada 120 ticks.
- Renderiza el clear pass mientras simula.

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

Resultado de tests:

- `sand3d-core`: 38 tests.
- `sand3d-runtime`: 28 tests.
- Total: 66 tests, 0 fallos.

Benchmarks:

- `scheduler_bench`: escalado sintético del scheduler nativo.
- `simulation_bench`: autómata sobre la escena demo determinista.
  - 1 thread: 4278.2 µs/tick.
  - 2 threads: 4114.1 µs/tick.
  - 4 threads: 3864.0 µs/tick.
  - 120 ticks medidos; 2582 movimientos aplicados, 3269 propuestos y 687 bloqueados.
  - El backend nativo se mantiene por debajo del presupuesto de 16.6 ms/tick.

Toolchain:

```text
rustc 1.100.1
cargo 1.100.1
rustup 1.29.3
targets: x86_64-pc-windows-msvc, wasm32-unknown-unknown
componentes: rustfmt, clippy
```

## 5. Limitaciones conocidas

1. El autómata implementa caída y diagonales simples; no hay fluidos, gases ni
   materiales complejos.
2. El outbox práctico usa `Vec<MoveIntent>` por worker; el layout reservado del
   outbox fijo en la arena es una representación futura/optimización.
3. El scheduler nativo crea hilos por fase; el pool persistente es futuro.
4. El coordinador WASM no tiene transporte real de workers.
5. No hay halos WASM de una celda.
6. El renderer solo limpia la pantalla.
7. `active` se recalcula tras movimientos; no hay optimización de sueño/vecindarios.
8. SoA con un `Vec` por campo; la arena única está pendiente.
9. `layout.rs` es fijo para 128³.
10. No hay guardado, carga, replay ni streaming.
11. No hay empaquetado web.

## 6. Deuda técnica consciente

- `ChunkScheduler` devuelve `Vec<ChunkScratch>`; falta una vista mutable
  disjunta si en el futuro se mueve la escritura al worker.
- `FrameSnapshot` no identifica región ni lista completa de chunks.
- La resincronización copia filas de 8 vóxeles por campo.
- El pool de hilos nativo no es persistente.
- El coordinador WASM es agnóstico de plataforma.
- `World::set` escribe ambos buffers.
- El outbox implementado aún no consume memoria reservada del layout canónico.

## 7. Próximos pasos

1. Implementar meshing de caras visibles con WGPU instancing.
2. Añadir cámara orbital e integración interactiva.
3. Conectar el renderer al runtime y a los snapshots.
4. Optimizar el scheduler nativo con pool persistente si el perfil lo requiere.
5. Conectar el transporte real de Web Workers.
6. Añadir sleep/activación por vecindario.
7. Añadir save/load versionado y replay.

## 8. Notas de coherencia

- La decisión vigente es **lock-free práctico** (ADR-002). La restricción original
  de “sin atómicos” quedó superada.
- El scheduler nativo usa `std::thread::scope` y un `AtomicUsize` como cursor;
  no hay locks en el dispatch (ADR-019).
- El coordinador WASM respeta ADR-004: workers aislados, mensajes, sin
  `SharedArrayBuffer`.
- El vocabulario `WorldCommand` vive en `sand3d-core` (ADR-017).
- El almacenamiento SoA por campo es una representación segura equivalente al
  layout canónico (ADR-018).
- La fase 4 introduce el scratch/outbox por worker, que queda formalizado en
  ADR-020.
