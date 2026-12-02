# Sand3D

Motor de simulación de arena 3D pensado como **librería integrable en un videojuego**, no como una demo cerrada. El mundo inicial es una región de **128 × 128 × 128 vóxeles** (2.097.152 vóxeles), con simulación determinista, doble buffer, chunks de 8³ y render WGPU por instancing de caras visibles.

## Estado actual

**Fase 4 completada: autómata de arena, outbox determinista y comandos.**

- Workspace Rust con crates separados por responsabilidad.
- Núcleo SoA, configuración de mundo, materiales e indexación con tests.
- Layout de arena documentado y verificado byte a byte.
- `World` con doble buffer, swap O(1), comandos de edición y resincronización selectiva de chunks sucios.
- `VoxelBuffer` SoA y `ChunkMeta` alineado a línea de caché con dirty/active flags y generación.
- Autómata determinista: la arena cae primero y luego prueba cuatro diagonales laterales.
- Outbox práctico por worker: cada scratch acumula `MoveIntent`s; el hilo principal los fusiona y ordena por `(target, source)`, con victoria del índice de origen más bajo.
- Las fases checkerboard Rojo/Negro se ejecutan dentro de cada tick con el scheduler nativo o el oráculo monohilo en WASM.
- `SandRuntime` con cola de comandos, pausa/reanudación, `tick`, `tick_static`, `tick_with`, snapshots y estadísticas de simulación.
- `NativeScheduler` con hilos de sistema, cursor atómico y sin `Mutex`/`RwLock` en el dispatch.
- `WasmCoordinator` con batches, epochs y contrato de mensajes para workers aislados (sin `SharedArrayBuffer`).
- Demo de escritorio que crea un mundo 128³, simula a 60 Hz fijos y registra contadores de simulación.
- Entrypoint WASM compilable para `wasm32-unknown-unknown`.
- Renderer WGPU independiente de `winit`.

El meshing instanciado y el transporte real de Web Workers todavía no están implementados: pertenecen a las fases 5–6. El runtime WASM usa de momento el scheduler monohilo determinista hasta conectar los workers.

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

# Benchmark de escalado del scheduler nativo
cargo run --release --example scheduler_bench -p sand3d-runtime
```

La demo abre una ventana de 1280 × 720. `Escape` o cerrar la ventana termina el proceso. La demo crea la escena de ejemplo y avanza la simulación a 60 Hz fijos, independientemente de la frecuencia de refresco; cada 120 ticks registra el coste medio, chunks simulados y movimientos aplicados/bloqueados. El renderer todavía solo dibuja un color de fondo; el pase instanciado llega en la Fase 5.

## Estructura del workspace

| Crate | Responsabilidad |
| --- | --- |
| `sand3d-core` | Simulación pura: configuración, materiales, indexación, layout, `VoxelBuffer`, `World`, comandos, autómata de arena y contrato de scratch/outbox. Sin ventana, GPU, hilos ni WASM. |
| `sand3d-runtime` | Orquestación: `SandRuntime`, cola de comandos, pausa, snapshots, fases, scheduler nativo, fusión de outboxes y contrato del coordinador WASM. Es la frontera entre el juego y la simulación. |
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
| 2 | `World` SoA, arena de doble buffer, swap y resincronización de chunks. **Completada.** |
| 3 | Scheduler checkerboard nativo y contrato del coordinador WASM. **Completada.** |
| 4 | Autómata de arena, outbox determinista y comandos de edición. **Completada.** |
| 5 | Meshing de caras visibles, instancing WGPU, cámara y demo interactiva. |
| 6 | Integración en videojuego: regiones, streaming, save/load, replay, API estable, transporte real de Web Workers y FFI opcional. |

## Limitaciones conocidas de la Fase 4

- El outbox implementado usa un `ChunkScratch` por worker con `Vec<MoveIntent>`, no el layout fijo de 3.968 B por chunk reservado en `layout.rs`. Es una representación equivalente y segura; el layout canónico queda para una optimización posterior.
- Cada fase fusiona y ordena las intenciones en el hilo principal. Es determinista y suficiente para validar el autómata, pero asigna y ordena por tick; falta medir y optimizar con cargas mayores.
- Los chunks con arena en reposo siguen marcados como activos y se escanean en cada tick. La optimización de sueño/activación por vecindario es trabajo futuro.
- El runtime WASM usa el scheduler monohilo determinista hasta que se conecte el transporte real de Web Workers en la Fase 6.
- El scheduler nativo crea hilos por fase; es correcto y sin locks, pero un pool persistente queda como optimización.
- No hay halos WASM implementados (solo el contrato de mensajes y el outbox lógico).
- El renderer solo ejecuta un clear pass; no hay meshing, buffers de instancias ni cámara.
- El almacenamiento SoA usa un `Vec` por campo; la consolidación en una arena única está pendiente y no afecta a la API.
- No hay guardado, carga, replay ni streaming de regiones.
- `wasm-pack`, `wasm-bindgen-cli` y `trunk` no son necesarios para `cargo check`, pero harán falta para empaquetar la demo web.

## Licencia

MIT OR Apache-2.0.
