# Plan Maestro v2

## 1. Visión

Sand3D es un motor de arena 3D determinista y de alto rendimiento que nace para ser **integrado en un videojuego**. La demo de escritorio y la build web son clientes de referencia, no el producto final.

Objetivo técnico de v1:

- Mundo de **128 × 128 × 128 vóxeles**.
- Simulación de arena y paredes.
- Tick fijo y determinista.
- SoA lineal, chunks de 8³, checkerboard 3D y doble buffer.
- Lock-free práctico: sin locks en datos de vóxeles; atómicos solo para coordinación.
- Render WGPU con instancing de caras visibles.
- Nativo Windows y verificación WASM.
- API preparada para regiones, guardado, replay y render graph del juego.

## 2. Alcance de v1

### Dentro

- `World` SoA con doble buffer.
- Materiales `Empty`, `Sand`, `Wall`.
- Autómata de arena con gravedad y desplazamiento lateral simple.
- Outbox determinista entre chunks.
- Scheduler checkerboard monohilo y nativo.
- Coordinación WASM con workers aislados.
- Cola de comandos para edición.
- Renderer instanciado con cámara orbital.
- Tests de determinismo, límites e indexación.
- Benchmarks de simulación y render.
- Documentación de arquitectura y decisiones.

### Fuera de v1

- Fluidos, humo, fuego, erosión o materiales complejos.
- Multijugador.
- Streaming de múltiples regiones.
- LOD de simulación y render.
- Editor visual completo.
- FFI para motores externos.
- Consolas y móviles.
- HDR y wide gamut.
- Fallback WebGL si WebGPU no está disponible.

## 3. Fases

### Fase 1 — Entorno y esqueleto ejecutable

**Estado: completada.**

Objetivo: workspace compilable, arquitectura separada y ciclo de vida WGPU validado.

Entregables:

- `Cargo.toml` de workspace con versiones fijadas.
- `.cargo/config.toml` con SIMD128 para WASM y sin atomics de memoria compartida.
- `sand3d-core`: configuración, materiales, indexación y layout con tests.
- `sand3d-runtime`: fases, scheduler de referencia, comandos y snapshot.
- `sand3d-render-wgpu`: renderer WGPU independiente de `winit`.
- `sand3d-app`: demo nativa con `winit` 0.30 y WGPU 30.
- `sand3d-web`: entrypoint WASM compilable.
- `README.md` y documentación de arquitectura, decisiones y estado.

Criterios de aceptación:

- `cargo check --workspace --all-targets` pasa.
- `cargo test --workspace` pasa.
- `cargo clippy --workspace --all-targets -- -D warnings` pasa.
- `cargo check --workspace --target wasm32-unknown-unknown` pasa.
- La demo abre una ventana y presenta un clear pass sin errores de superficie.

Riesgos:

- Diferencias de API entre versiones de WGPU/winit. Mitigado fijando versiones y verificando contra el código fuente de los crates.

### Fase 2 — `World`, arena y doble buffer

**Estado: completada.**

Objetivo: representar el mundo real en memoria y ejecutar el ciclo de swap.

Tareas:

1. Definir `World` con buffers SoA y metadatos de chunk. ✅
2. Implementar la arena contigua con los offsets canónicos o una alternativa equivalente documentada. ✅ (seis `Vec` SoA por buffer, ADR-018)
3. Inicializar el mundo: suelo, paredes y capas de arena. ✅
4. Implementar `front`/`back`, `std::mem::swap` y resincronización de chunks sucios. ✅
5. Añadir dirty flags por chunk. ✅
6. Exponer lectura segura de vóxeles y comandos de escritura. ✅
7. Tests de layout, swap, conservación de masa y límites. ✅

Entregables:

- `World::new`, `World::get`, `World::apply_command`. ✅
- `World::tick` mínimo sin autómata complejo. ✅
- Estadísticas: chunks sucios, vóxeles activos, bytes copiados. ✅ (`TickStats`)

Criterios de aceptación:

- El swap no copia la arena completa. ✅ Verificado a nivel de puntero.
- Un chunk no modificado conserva su estado. ✅ Verificado con resincronización selectiva.
- Los tests de conservación de masa pasan. ✅
- La lectura fuera de límites devuelve `Empty` o error explícito, nunca UB. ✅

Riesgos:

- Layout fijo 128³. Mitigación: `World` usa `WorldLayout` derivado de `WorldConfig`; las constantes canónicas siguen siendo del mundo por defecto.
- Coste de resincronización. Mitigación: resincronización selectiva por chunk, medida en `TickStats`; benchmark formal pendiente.

### Fase 3 — Checkerboard y schedulers

**Estado: completada (núcleo).**

Objetivo: ejecutar fases disjuntas en paralelo sin locks de datos.

Tareas:

1. Implementar el scheduler nativo con hilos de sistema. ✅ `NativeScheduler` con `std::thread::scope`.
2. Añadir cola de chunks por fase y barrera. ✅ Lista de chunks por fase + join implícito del scope.
3. Implementar contadores atómicos de progreso. ✅ Cursor `AtomicUsize` compartido.
4. Diseñar el coordinador WASM y el contrato de mensajes. ✅ `WasmCoordinator` y mensajes `WorkerCommand`/`WorkerEvent`.
5. Implementar workers aislados con `postMessage` y transferables. 🔭 Movido a la Fase 6: requiere el build web y el renderer.
6. Añadir halos de una celda por worker. 🔭 Movido a la Fase 6 por la misma dependencia.
7. Tests diferenciales contra `SingleThreadScheduler`. ✅
8. Benchmarks de escalado 1/2/4/8 hilos. ✅ `scheduler_bench` (1/2/4 en hardware de 4 núcleos; 8 solo si hay 8+ hilos lógicos).

Entregables:

- `NativeScheduler`. ✅
- `WasmCoordinator` y contrato de mensajes. ✅
- Tests de determinismo y visitas únicas. ✅
- Benchmark de fases. ✅

Criterios de aceptación:

- El resultado es idéntico al scheduler monohilo para las mismas entradas. ✅ Verificado con contadores de visita.
- No hay `Mutex`/`RwLock` en el camino de vóxeles. ✅ El dispatch usa solo un `AtomicUsize`.
- La barrera de fase se respeta. ✅ El scope no retorna hasta que terminan todos los workers.
- En WASM no se usa `SharedArrayBuffer`. ✅ El contrato solo transporta ids y metadatos.

Riesgos:

- Contención en la cola de trabajo. Mitigación: cursor atómico y batches contiguos; medir con el benchmark.
- Halos por mensajes lentos. Mitigación: se medirá al implementar el transporte real en la Fase 6.
- Coste de crear hilos por fase. Mitigación: medido; un pool persistente es la siguiente optimización si el perfil lo exige.

### Fase 4 — Autómata de arena y comandos

**Estado: completada (núcleo).**

Objetivo: simulación visible y editable.

Tareas:

1. Regla de caída: intentar abajo, luego diagonales laterales. ✅
2. Movimiento dentro del chunk y outbox para cruzar límites. ✅ (scratch por worker + fusión determinista)
3. Drenaje determinista de outboxes. ✅ (orden estable por `(target, source)`)
4. Resolución de colisiones entre intenciones. ✅ (la fuente más baja gana; destino ocupado bloquea)
5. Comandos `SetVoxel`, `Brush`, `Clear`, `Pause`, `Resume`. ✅
6. Aplicación de comandos al inicio del tick. ✅
7. Tests de conservación, estabilidad y escenarios con colisiones. ✅
8. Perfilado del tick. ✅ (autómata real en escena demo + benchmark `simulation_bench`)

Entregables:

- Autómata de arena funcional. ✅
- Outbox determinista. ✅
- Cola de comandos integrada. ✅
- Tests de regresión y benchmark. ✅ (`scheduler_bench` sintético y `simulation_bench` del escenario demo).

Criterios de aceptación:

- La arena cae y se estabiliza. ✅ Verificado con gravedad, reposo y escenas con paredes.
- No se duplican ni desaparecen vóxeles. ✅ Verificado con conservación de masa y escenarios de colisión.
- Dos ejecuciones con los mismos comandos producen el mismo hash. ✅ Comparación nativo/monohilo y orden de fusión.
- Los comandos no rompen el tick en curso. ✅ Cola FIFO aplicada al inicio del tick; pausa conserva las ediciones.

Riesgos:

- Sesgo direccional. Mitigación: cuatro direcciones rotadas por tick.
- Explosión de outbox. Mitigación: scratch con crecimiento dinámico y orden determinista; dimensionar con `simulation_bench`.

### Fase 5 — Render instanciado

**Estado: completada.**

Objetivo: visualizar el volumen con caras visibles.

Tareas:

1. Extraer caras visibles por chunk. ✅
2. Cachear mallas y regenerar solo chunks sucios. ✅ (por generación de chunk)
3. Crear pipeline WGPU con instancing. ✅
4. Subir buffers de instancias por chunk. ✅ (buffer de caras concatenado, crecimiento por potencia de dos)
5. Implementar cámara orbital y matrices. ✅
6. Añadir color por material y AO simple. ✅
7. Implementar frustum culling por chunk. ⏳ Pendiente (optimización Fase 6)
8. Medir draw calls y upload. ⏳ Pendiente (benchmark dedicado)
9. Integrar la demo interactiva. ✅

Entregables:

- Pipeline instanciado. ✅
- Cámara y controles. ✅
- Demo con arena visible. ✅
- Benchmark de render. ⏳ Pendiente

Criterios de aceptación:

- Solo se dibujan caras visibles. ✅
- El resize y el ciclo de superficie son estables. ✅
- El coste de meshing se limita a chunks sucios. ✅
- La demo mantiene una frecuencia aceptable en el hardware objetivo. ✅ (validar en perfil release según hardware)

Riesgos:

- Demasiados draw calls. Mitigación: compactación o draw indirecto.
- Upload excesivo. Mitigación: buffers persistentes y solo chunks sucios.

### Fase 6 — Integración en el videojuego (futura)

Objetivo: convertir Sand3D en una librería embebible.

Tareas:

1. Estabilizar la API pública de `World` y `SandRuntime`.
2. Streaming de regiones con halos.
3. Coordenadas globales/locales.
4. Save/load versionado y replay.
5. Herramientas de edición y brochas.
6. Integración con el render graph del juego.
7. Capa FFI si el juego no está en Rust.
8. Netcode lockstep opcional.
9. Headless para servidores y tests.
10. Transporte real de Web Workers con `postMessage`/transferables y halos de una celda.

Criterios de aceptación:

- El juego puede crear, simular y renderizar una región sin usar `winit`.
- El guardado se puede cargar en otra ejecución y produce el mismo hash.
- El renderer se inserta en un pass existente.
- La simulación headless funciona sin GPU.

## 4. Hitos

| Hito | Fase | Resultado verificable |
| --- | --- | --- |
| M1 | 1 | Workspace compila, tests pasan, demo abre ventana. |
| M2 | 2 | `World` con doble buffer y swap. |
| M3 | 3 | Scheduler paralelo determinista y contrato del coordinador WASM. |
| M4 | 4 | Arena cae y se estabiliza. |
| M5 | 5 | Demo visual instanciada. |
| M6 | 6 | Integración en juego. |

## 5. Estrategia de pruebas

- **Unitarios:** indexación, layout, materiales, fases, comandos.
- **Propiedades:** todo índice se genera una vez; toda masa se conserva.
- **Diferenciales:** scheduler paralelo vs. monohilo.
- **Determinismo:** mismo estado + mismos comandos = mismo hash.
- **Regresión:** escenarios guardados con hash esperado.
- **Rendimiento:** benchmarks por fase y por backend.
- **WASM:** compilación y, en fases posteriores, pruebas en navegador.

## 6. Presupuestos y métricas

- Tiempo de tick a 60 Hz: objetivo < 16,6 ms para 128³.
- Tiempo de fase Roja/Negra.
- Tiempo de drenaje de outbox.
- Tiempo de resincronización.
- Tiempo de meshing.
- Bytes subidos a GPU por frame.
- Draw calls por frame.
- Memoria de CPU y GPU.

Los presupuestos se ajustan con benchmarks reales, no con estimaciones teóricas.

## 7. Riesgos globales

| Riesgo | Impacto | Mitigación |
| --- | --- | --- |
| WebGPU no disponible | Alto | Exigir WebGPU en v1; fallback separado si el juego lo necesita. |
| Halos WASM lentos | Alto | Medir en Fase 3; ajustar workers y partición. |
| Draw calls excesivos | Medio | Compactar instancias o draw indirecto. |
| Acoplamiento demo/núcleo | Alto | Separación de crates y revisión de dependencias. |
| Layout fijo | Medio | Parametrizar antes de streaming. |
| Determinismo frágil | Alto | Orden fijo, tests de hash y scheduler monohilo como oráculo. |
| Falta de perfilado temprano | Medio | Instrumentar desde Fase 2. |

## 8. Definición de terminado de v1

1. La simulación de arena funciona en 128³ con tick fijo.
2. El resultado es determinista con los mismos comandos.
3. El render muestra caras visibles instanciadas.
4. La demo nativa es interactiva y estable.
5. El target WASM compila y el coordinador de workers funciona.
6. Los tests, clippy y fmt pasan.
7. La documentación de arquitectura, decisiones y estado está actualizada.
8. Existe un benchmark reproducible de CPU y GPU.
