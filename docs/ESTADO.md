# Estado del proyecto

**Fecha:** 2026-12-02  
**Fase actual:** Fase 1 completada. Fase 2 pendiente de inicio.

## 1. Resumen

Sand3D ya tiene un workspace Rust compilable, una arquitectura de crates separada y un ciclo de vida WGPU validado en escritorio. La simulación de arena todavía no existe: el siguiente paso es construir `World`, la arena SoA y el doble buffer.

## 2. Estado por fase

| Fase | Estado | Notas |
| --- | --- | --- |
| 1. Entorno y esqueleto | ✅ Completada | Workspace, renderer bootstrap, demo nativa, entrypoint WASM. |
| 2. `World` y doble buffer | ⏳ Pendiente | Siguiente fase. |
| 3. Checkerboard y schedulers | ⏳ Pendiente | Incluye coordinador WASM. |
| 4. Autómata y comandos | ⏳ Pendiente | Arena visible. |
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
- Tests de offsets, alineación y capacidad de outbox.

### `sand3d-runtime`

- `Phase::{Red, Black}` y cálculo por paridad de chunk.
- `ChunkScheduler` como trait de scheduler.
- `SingleThreadScheduler` determinista y monohilo.
- `chunks_for_phase` con orden ascendente.
- `WorldCommand` y `CommandQueue` FIFO.
- `FrameSnapshot` mínimo con tick y buffer frontal.
- Tests de fases, visitas únicas y orden de comandos.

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
- Cierre con `Escape` o botón de cerrar.
- Bucle de redibujado continuo para validar la superficie.

### `sand3d-web`

- Entrypoint WASM con `wasm_bindgen(start)`.
- Instalación de `console_error_panic_hook`.
- Llamada al stub de `sand3d-app` en WASM.
- Compila para `wasm32-unknown-unknown`.

## 4. Verificación

Comandos ejecutados en Windows con Rust 1.100.1:

```text
cargo check --workspace --all-targets          ✅
cargo test --workspace                         ✅ 15 tests
cargo clippy --workspace --all-targets -- -D warnings  ✅
cargo fmt --all -- --check                     ✅
cargo check --workspace --target wasm32-unknown-unknown ✅
```

Resultado de tests:

- `sand3d-core`: 11 tests.
- `sand3d-runtime`: 4 tests.
- Total: 15 tests, 0 fallos.

Prueba de humo nativa:

```text
target\debug\sand3d.exe ejecutado durante 6 s
[INFO sand3d_app::native] Using GPU: Radeon (TM) RX 470 Graphics (Vulkan, DiscreteGpu)
```

La ventana se mantuvo abierta y se cerró sin errores de superficie.

Toolchain:

```text
rustc 1.100.1
cargo 1.100.1
rustup 1.29.3
targets: x86_64-pc-windows-msvc, wasm32-unknown-unknown
componentes: rustfmt, clippy
```

## 5. Limitaciones conocidas

1. **No hay simulación.** `World` no existe como estructura de datos; solo están las constantes y helpers.
2. **El renderer solo limpia la pantalla.** No hay pipeline, meshing, cámara ni instancias.
3. **No hay workers nativos ni WASM.** Solo existe el scheduler monohilo de referencia.
4. **El layout es fijo para 128³.** El streaming de regiones requerirá parametrización.
5. **No hay guardado, carga, replay ni streaming.**
6. **No hay benchmarks.** Se añadirán desde la Fase 2.
7. **No hay repositorio Git inicializado.**
8. **No hay empaquetado web.** `wasm-pack`, `wasm-bindgen-cli` y `trunk` no están instalados; `cargo check` no los necesita.
9. **La demo usa bucle continuo.** El frame pacing y la simulación a tick fijo llegan en fases posteriores.
10. **El fallback WebGL no está previsto.** Si el navegador no soporta WebGPU, no habrá render WGPU en v1.

## 6. Deuda técnica consciente

- `FrameSnapshot` es mínimo y cambiará en Fase 2.
- `WorldConfig` es genérico, pero `layout.rs` usa constantes del mundo por defecto.
- El renderer no expone aún un `RenderGraph` ni un pass inyectable.
- El outbox está dimensionado pero no implementado.
- La política de resincronización de chunks tras el swap está documentada, no implementada.
- El scheduler nativo y el WASM comparten trait, pero solo existe la implementación monohilo.

## 7. Próximos pasos

1. Implementar `World` en `sand3d-core` con buffers SoA y metadatos de chunk.
2. Añadir inicialización del mundo y lectura/escritura de vóxeles.
3. Implementar `front`/`back`, swap y dirty flags.
4. Añadir el primer test de conservación de masa.
5. Diseñar el scheduler nativo y el contrato de mensajes WASM.
6. Instrumentar tiempos de tick antes de optimizar.
7. Actualizar la documentación y Memory MCP al cerrar cada fase.

## 8. Notas de coherencia

- La decisión vigente es **lock-free práctico** (ADR-002). La restricción original de “sin atómicos” quedó superada.
- El skill de arquitectura fue actualizado para reflejar la decisión vigente: prohibidos `Mutex`/`RwLock` en vóxeles, atómicos permitidos solo para coordinación.
- La demo nativa es un cliente de referencia; el núcleo no depende de ella.
