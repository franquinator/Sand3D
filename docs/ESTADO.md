# Estado del proyecto

**Fecha:** 2026-12-02  
**Fase actual:** Fase 2 completada. Fase 3 pendiente de inicio.

## 1. Resumen

Sand3D ya representa el mundo real en memoria y ejecuta el ciclo completo de doble buffer. Existen `World`, `VoxelBuffer`, metadatos de chunk y `SandRuntime`; la demo nativa crea un mundo 128³, lo tickea cada frame e instrumenta el coste por tick.

La simulación de arena (autómata, outbox y movimiento de partículas) todavía no existe: el gancho `World::tick_with` está preparado para que la Fase 3/4 lo conecte. El renderer sigue haciendo solo un clear pass.

## 2. Estado por fase

| Fase | Estado | Notas |
| --- | --- | --- |
| 1. Entorno y esqueleto | ✅ Completada | Workspace, renderer bootstrap, demo nativa, entrypoint WASM. |
| 2. `World` y doble buffer | ✅ Completada | SoA, comandos, swap, resincronización selectiva, stats y tests. |
| 3. Checkerboard y schedulers | ⏳ Pendiente | Siguiente fase. Incluye coordinador WASM. |
| 4. Autómata y comandos | ⏳ Pendiente | Reglas de arena y outbox determinista. |
| 5. Render instanciado | ⏳ Pendiente | Caras visibles y cámara. |
| 6. Integración en juego | 🔭 Futura | No forma parte de la entrega inicial. |

## 3. Qué existe hoy

### `sand3d-core`

- `WorldConfig` con validación de dimensiones, chunk size y volumen.
- Constantes del mundo 128³: 2.097.152 vóxeles, 4096 chunks, 512 vóxeles por chunk.
- `Material` con IDs estables: `Empty = 0`, `Sand = 1`, `Wall = 2`.
- Indexación lineal, de chunk y local, con tests de cobertura.
- Layout canónico de arena:
  - buffers frontal/trasero de 12 MiB cada uno,
  - colores estáticos de 8 MiB,
  - metadatos de chunk de 256 KiB,
  - outboxes de ~15,5 MiB,
  - total 50.069.504 B (~47,75 MiB).
- `VoxelBuffer`: almacenamiento SoA con seis `Vec<u8>` (`material`, `velocity_x/y/z`, `flags`, `auxiliary`), accesores tipados y `clear`.
- `ChunkMeta`: estructura de 64 B alineada a línea de caché con `AtomicU8` de flags (`CHUNK_DIRTY`, `CHUNK_ACTIVE`) y `AtomicU32` de generación.
- `World`:
  - layout parametrizado por `WorldConfig`,
  - doble buffer `front`/`back` con `std::mem::swap` O(1),
  - lectura/escritura segura con `get`, `get_checked`, `set`,
  - comandos `SetVoxel`, `Brush`, `Clear`,
  - resincronización selectiva de chunks sucios,
  - `tick`, `tick_with`, `TickStats`, conteo de materiales,
  - escena demo determinista con suelo, perímetro y bloque de arena.
- Tests de límites, swap a nivel de puntero, resincronización selectiva, metadatos, conservación de masa, igualdad de buffers, escritura simulada en `back` y escena demo.

### `sand3d-runtime`

- `SandRuntime`: posee `World` + `CommandQueue`, gestiona pausa/reanudación, drena comandos y produce `TickStats`.
- Commands `Pause`/`Resume` consumidos por el runtime; las ediciones se aplican incluso en pausa.
- `FrameSnapshot` ampliado con `tick`, `front_buffer`, `dirty_chunks` y `active_chunks`.
- `dirty_chunks()` para que el renderer remeshe solo lo cambiado.
- `Phase::{Red, Black}`, `ChunkScheduler` y `SingleThreadScheduler` (oráculo monohilo para la Fase 3).
- `CommandQueue` FIFO; el vocabulario `WorldCommand` vive en `sand3d-core` y se reexporta aquí.

### `sand3d-render-wgpu`

- `Renderer` con superficie, device, queue y configuración.
- Creación de instancia WGPU con `InstanceDescriptor` por valor.
- Selección de formato sRGB, present mode y alpha mode.
- Manejo de `CurrentSurfaceTexture`: éxito, subóptimo, timeout, ocluido, outdated, lost y validación.
- Presentación con `Queue::present`.
- `resize` y reconfiguración de superficie.
- Clear pass de la Fase 1.
- Sin dependencia de `winit`.

### `sand3d-app`

- Demo nativa con `winit` 0.30 `ApplicationHandler`.
- Ventana 1280 × 720, título con las dimensiones del mundo.
- Creación de `Arc<Window>` y `Surface<'static>`.
- Inicialización de adapter/device/queue con `pollster`.
- Mundo demo 128³ creado con `SandRuntime::with_demo_scene` y tickeado cada frame.
- Log de creación del mundo y de la media de tick cada 120 ticks.
- Cierre con `Escape` o botón de cerrar.

### `sand3d-web`

- Entrypoint WASM con `wasm_bindgen(start)`.
- Instalación de `console_error_panic_hook`.
- Llamada al stub de `sand3d-app` en WASM.
- Compila para `wasm32-unknown-unknown`.

## 4. Verificación

Comandos ejecutados en Windows con Rust 1.100.1:

```text
cargo check --workspace --all-targets          ✅
cargo test --workspace                         ✅ 40 tests
cargo clippy --workspace --all-targets -- -D warnings  ✅
cargo fmt --all -- --check                     ✅
cargo check --workspace --target wasm32-unknown-unknown ✅
```

Resultado de tests:

- `sand3d-core`: 32 tests.
- `sand3d-runtime`: 8 tests.
- Total: 40 tests, 0 fallos.

Prueba de humo nativa (8 s):

```text
[INFO sand3d_app::native] Using GPU: Radeon (TM) RX 470 Graphics (Vulkan, DiscreteGpu)
[INFO sand3d_app::native] World 128x128x128: 4096 chunks, 167936 sand, 80900 wall, 12 MiB per buffer
[INFO sand3d_app::native] tick=120 avg=44.0us dirty=0 active=384 front=0
[INFO sand3d_app::native] tick=1200 avg=27.1us dirty=0 active=384 front=0
```

La ventana se mantuvo abierta y se cerró sin errores de superficie. El tick medio se estabiliza en torno a 23–31 µs con el mundo demo y sin autómata.

Toolchain:

```text
rustc 1.100.1
cargo 1.100.1
rustup 1.29.3
targets: x86_64-pc-windows-msvc, wasm32-unknown-unknown
componentes: rustfmt, clippy
```

## 5. Limitaciones conocidas

1. **No hay autómata de arena.** `World::tick` no modifica vóxeles; el gancho `tick_with` espera al scheduler de la Fase 3 y a las reglas de la Fase 4.
2. **El renderer solo limpia la pantalla.** No hay pipeline, meshing, cámara ni instancias.
3. **No hay workers nativos ni WASM.** Solo existe el scheduler monohilo de referencia.
4. **`active` no se limpia automáticamente.** Un chunk marcado activo permanece activo hasta que el código llame a `clear_chunk_active`; la Fase 4 debe gestionar la activación.
5. **El almacenamiento SoA usa un `Vec` por campo.** Es equivalente seguro al layout canónico de arena única; la consolidación en una sola arena queda pendiente y no afecta a la API pública.
6. **`layout.rs` es fijo para 128³.** `World` usa un layout derivado de `WorldConfig`, pero las constantes canónicas de offsets siguen siendo del mundo por defecto.
7. **No hay guardado, carga, replay ni streaming.**
8. **No hay benchmarks formales.** Solo la instrumentación de tick de la demo.
9. **No hay empaquetado web.** `wasm-pack`, `wasm-bindgen-cli` y `trunk` no están instalados; `cargo check` no los necesita.
10. **La demo usa bucle continuo y un tick por frame.** El tick fijo a 60 Hz y el frame pacing llegan con el scheduler.
11. **El fallback WebGL no está previsto.** Si el navegador no soporta WebGPU, no habrá render WGPU en v1.

## 6. Deuda técnica consciente

- `FrameSnapshot` todavía no identifica la región ni el rango de chunks; se ampliará con el streaming.
- El renderer no expone aún un `RenderGraph` ni un pass inyectable.
- El outbox está dimensionado pero no implementado.
- La resincronización copia filas de 8 vóxeles por campo porque un chunk no es contiguo en el layout canónico; se puede optimizar con un layout de chunk contiguo o arena segmentada.
- El scheduler nativo y el WASM comparten trait, pero solo existe la implementación monohilo.
- `World::set` escribe ambos buffers y marca sucio; durante un tick, la simulación debe usar `back_mut()` + `mark_chunk_dirty` para respetar el ciclo.

## 7. Próximos pasos

1. Implementar el scheduler nativo checkerboard con hilos de sistema.
2. Añadir la cola de chunks por fase y la barrera entre Rojo y Negro.
3. Diseñar el coordinador WASM y el contrato de mensajes para workers aislados.
4. Conectar `World::tick_with` al scheduler para simular de verdad.
5. Implementar el autómata de arena y el outbox determinista en Fase 4.
6. Instrumentar tiempos por fase antes de optimizar.
7. Actualizar la documentación y Memory MCP al cerrar cada fase.

## 8. Notas de coherencia

- La decisión vigente es **lock-free práctico** (ADR-002). La restricción original de “sin atómicos” quedó superada.
- El skill de arquitectura fue actualizado para reflejar la decisión vigente: prohibidos `Mutex`/`RwLock` en vóxeles, atómicos permitidos solo para coordinación.
- El vocabulario `WorldCommand` vive en `sand3d-core` (ADR-017); la cola sigue en `sand3d-runtime`.
- El almacenamiento SoA por campo es una representación segura equivalente al layout canónico (ADR-018).
- La demo nativa es un cliente de referencia; el núcleo no depende de ella.
- El repositorio Git está inicializado; la Fase 1 se congeló en `dcd92b2`.
