---
name: arena-3d-architecture
description: Reglas de diseño para motor de arena 3D multihilo, SoA, lock-free práctico, WGPU y workers aislados.
---
# Directrices Obligatorias de Ingeniería:
- Lock-free práctico: quedan PROHIBIDOS `Mutex` y `RwLock` en los datos de vóxeles y en el hot loop. Los tipos atómicos de hardware (`std::sync::atomic`) se permiten únicamente para scheduling, dirty flags, contadores y handoff de buffers; las barreras de fase también están permitidas.
- Todos los datos de vóxeles deben estructurarse bajo el patrón SoA (Structure of Arrays) en vectores lineales planos indexados matemáticamente mediante `x + y * W + z * W * H`.
- La mutación y movimiento de partículas debe aislarse geométricamente dividiendo el espacio en sub-bloques (chunks) y procesándolos mediante un patrón Spatial Checkerboard 3D en fases disjuntas alternas (Rojo y Negro).
- Las actualizaciones de estado deben utilizar Doble Buffering limpio e intercambio de punteros mediante `std::mem::swap`.
- El render debe usar WGPU e instancing de caras visibles. La ventana, el event loop y el render graph del juego no deben contaminar el núcleo de simulación.
- El código generado debe ser compatible de forma nativa para Windows (.exe con hilos de SO y DirectX 12/Vulkan a través de WGPU) y para la Web (WASM con WebGPU y Web Workers aislados comunicados por `postMessage`/transferables, sin `SharedArrayBuffer` ni COOP/COEP).
