# Sand3D

Motor de simulación de arena 3D pensado como **librería integrable en un videojuego**, no como una demo cerrada. El mundo inicial es una región de **128 × 128 × 128 vóxeles** (2.097.152 vóxeles), con simulación determinista, doble buffer, chunks de 8³ y render WGPU por instancing de caras visibles.

## Estado actual

**Fase 1 completada: entorno y esqueleto ejecutable.**

- Workspace Rust con crates separados por responsabilidad.
- Núcleo SoA, configuración de mundo, materiales e indexación con tests.
- Layout de arena documentado y verificado byte a byte.
- Runtime con fases checkerboard, scheduler de referencia y cola de comandos.
- Renderer WGPU independiente de `winit`.
- Demo de escritorio con `winit` + WGPU que crea superficie, adapter, device y presenta un clear pass.
- Entrypoint WASM compilable para `wasm32-unknown-unknown`.

La simulación de arena, el meshing instanciado y los workers WASM todavía no están implementados: pertenecen a las fases 2–5.

## Inicio rápido

Requisitos:

- Rust estable con los targets `x86_64-pc-windows-msvc` y `wasm32-unknown-unknown`.
- En Windows, `cargo`/`rustc` deben estar en el `PATH` (normalmente `%USERPROFILE%\.cargo\bin`).

```powershell
# Compilar y ejecutar la demo de escritorio
cargo run -p sand3d-app --bin sand3d

# Verificar todo el workspace
cargo check --workspace --all-targets
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check

# Verificar el target web (sin empaquetar todavía)
cargo check --workspace --target wasm32-unknown-unknown
```

La demo abre una ventana de 1280 × 720. `Escape` o cerrar la ventana termina el proceso. En esta fase solo se dibuja un color de fondo: sirve para validar el ciclo de vida de la superficie y la inicialización de WGPU.

## Estructura del workspace

| Crate | Responsabilidad |
| --- | --- |
| `sand3d-core` | Simulación pura: configuración, materiales, indexación y layout de memoria. Sin ventana, GPU, hilos ni WASM. |
| `sand3d-runtime` | Scheduler, fases, comandos y snapshots. Es la frontera entre el juego y la simulación. |
| `sand3d-render-wgpu` | Renderer WGPU reutilizable. No posee ventana ni event loop. |
| `sand3d-app` | Cliente de escritorio de referencia: `winit` + WGPU. |
| `sand3d-web` | Entrypoint WASM y, en fases posteriores, coordinación de Web Workers. |

Dirección de dependencias:

```text
sand3d-core
    ↑
sand3d-runtime
    ↑
sand3d-render-wgpu      sand3d-app (nativo)
                                ↑
                          sand3d-web (WASM)
```

`sand3d-render-wgpu` no depende de `winit`. `sand3d-core` no depende de nada del workspace.

## Invariantes de diseño

1. **SoA lineal.** Cada campo vive en un array plano. El índice canónico es `x + y * W + z * W * H`.
2. **Chunks de 8³.** El mundo 128³ se divide en 16³ = 4096 chunks de 512 vóxeles.
3. **Spatial Checkerboard 3D.** Un chunk es Rojo si `(cx + cy + cz) & 1 == 0`; Negro en caso contrario. Las fases se procesan de forma disjunta.
4. **Doble buffer.** Se lee del buffer frontal inmutable y se escribe en el buffer trasero propio. Al cerrar el tick se hace `std::mem::swap`.
5. **Lock-free práctico.** Sin `Mutex`/`RwLock` en datos de vóxeles ni en el hot loop. Los atómicos se reservan para scheduling, dirty flags, contadores y handoff; las barreras de fase están permitidas.
6. **Comandos, no mutación directa.** Input, herramientas, scripting o red emiten comandos que el runtime aplica al inicio de un tick.
7. **Renderer como librería.** El renderer recibe recursos ya creados y dibuja el volumen dentro del render graph del juego.
8. **WASM sin memoria compartida.** Workers aislados con `postMessage` y buffers transferibles. Sin `SharedArrayBuffer`, sin COOP/COEP.
9. **El mundo 128³ es una región.** La API no debe asumir que existirá una sola región para siempre.

## Documentación

- [Plan maestro](docs/PLAN_MAESTRO.md): fases, alcance, criterios de aceptación y riesgos.
- [Arquitectura](docs/ARQUITECTURA.md): memoria, chunks, concurrencia, renderer, WASM e integración con el juego.
- [Decisiones](docs/DECISIONES.md): registro de decisiones de arquitectura (ADR).
- [Estado](docs/ESTADO.md): qué existe hoy, qué se verificó y qué falta.

## Roadmap resumido

| Fase | Entrega |
| --- | --- |
| 1 | Entorno, workspace, renderer bootstrap y entrypoint nativo. **Completada.** |
| 2 | `World` SoA, arena de doble buffer, swap y resincronización de chunks. |
| 3 | Scheduler checkerboard nativo y coordinador WASM con workers aislados. |
| 4 | Autómata de arena, outbox determinista y comandos de edición. |
| 5 | Meshing de caras visibles, instancing WGPU, cámara y demo interactiva. |
| 6 | Integración en videojuego: regiones, streaming, save/load, replay, API estable y FFI opcional. |

## Limitaciones conocidas de la Fase 1

- No hay simulación: `World` todavía no existe como estructura de datos.
- El renderer solo ejecuta un clear pass.
- No hay meshing, buffers de instancias ni cámara.
- No hay workers nativos ni WASM; el scheduler de referencia es monohilo.
- No hay guardado, carga, replay ni streaming de regiones.
- `wasm-pack`, `wasm-bindgen-cli` y `trunk` no son necesarios para `cargo check`, pero harán falta para empaquetar la demo web.
- No hay repositorio Git inicializado en este directorio.

## Licencia

MIT OR Apache-2.0.
