# Optimizaciones posibles

**Fecha:** 2026-12-02  
**Alcance:** mejoras de rendimiento que aplican a EXE y web (lógica compartida), con notas de plataforma cuando corresponda.

Este documento lista optimizaciones candidatas. No todas tienen el mismo impacto; antes de implementar, perfilar con el benchmark del scheduler, los contadores de tick y FPS.

## 1. Dormir chunks estables (alto impacto, medio) — **Implementado (básico)**

**Problema:** los chunks con arena en reposo pueden seguir marcados como activos y se escanean cada tick. El README/ESTADO ya lo señalan como limitación.

**Idea:** un chunk solo debe estar activo si contiene arena que puede moverse o si un vecino puede afectarlo.

**Implementación posible:**
- En `World::apply_moves`, al reescanear, marcar activo solo si el chunk tiene arena con celda vacía debajo/diagonal posible, o si recibió/escribió cambios relevantes.
- Mantener un “vecindario despierto”: si un chunk se activa o recibe arena, marcar activos también los chunks vecinos que podrían recibir caída/diagonal (6 vecinos o los necesarios por la regla).
- Añadir un contador `stable_ticks` en `ChunkMeta` o un flag derivado: si no hubo movimientos aplicados y no hubo cambios de borde, dormir.
- Validar con el test determinista: dormir no debe cambiar el hash final.

**Riesgo:** dormir de más deja arena flotante; dormir de menos no gana nada. Hacerlo conservador al inicio.

## 2. Greedy meshing de caras visibles (alto impacto, medio-alto)

**Problema:** el renderer genera una instancia por cara visible de vóxel. Muchos vóxeles adyacentes con la misma cara/material generan instancias redundantes.

**Idea:** fusionar rectángulos de caras coplanares del mismo material/orientación en una sola instancia/cuadrilátero.

**Implementación posible:**
- Mantener el cache por chunk, pero cambiar la extracción: por cada slice del chunk y por orientación, construir una máscara 8×8 de caras visibles y aplicar greedy meshing 2D.
- La salida puede seguir siendo `Face` instanciada (ampliando el quad con escala) o un buffer de vértices por chunk. Si se mantiene instancing, agregar tamaño/escala por instancia en el formato de cara.
- Actualizar `voxel.wgsl` para soportar instancias con ancho/alto en celdas.
- Invalidar solo por generación de chunk, como hoy.

**Riesgo:** cambia el formato GPU/CPU de instancias; requiere cuidado con AO/bordes para no crear artefactos visibles.

## 3. Frustum culling por chunk (medio-alto impacto, bajo-medio)

**Problema:** se generan/suben/dibujan chunks aunque estén fuera de cámara.

**Idea:** probar AABB de chunk contra el frustum de la cámara antes de meshear/subir/dibujar.

**Implementación posible:**
- En `sand3d-render-wgpu`, calcular planes de frustum desde la matriz view-projection de `Camera`.
- Para cada chunk sucio o visible, probar AABB `(cx*8..cx*8+8, ...)`. Si está fuera, omitir upload/draw, pero mantener cache si sirve.
- Empezar por culling de draw; luego evitar rebuild/upload de chunks no visibles si el costo de rebuild es alto.

**Riesgo:** bajo. El bug típico es un frustum mal calculado que culea chunks visibles; añadir margen/epsilon.

## 4. Reutilizar uploads y evitar rebuild completo (medio impacto, medio)

**Problema:** el renderer concatena caras CPU-side y sube datos cada frame cuando hay cambios; conviene minimizar trabajo cuando no hay dirty chunks.

**Idea:** separar cache CPU por chunk de buffers GPU por chunk o regiones persistentes.

**Implementación posible:**
- Mantener `mesh_cache` por chunk (ya existe) y un buffer GPU por chunk o un allocator simple en un buffer grande.
- Si la generación del chunk no cambió y el frustum lo incluye, no reconstruir ni re-subir.
- Para muchos chunks dirty, evaluar `wgpu::Queue::write_buffer` por rango vs buffer staging; medir.
- A futuro, draw indirecto para eliminar reconstrucción de listas de draw en CPU.

**Riesgo:** complejidad de gestión de memoria GPU; empezar por “no re-subir si nada cambió”.

## 5. Outbox sin allocaciones por tick (medio impacto, bajo-medio)

**Problema:** `ChunkScratch` usa `Vec<MoveIntent>`; se crean/crecen por tick/fase.

**Idea:** reusar memoria entre ticks.

**Implementación posible:**
- Mantener scratches persistentes en runtime/scheduler y llamar `clear()` (ya existe) sin soltar capacidad.
- Para una versión más fuerte, usar el layout fijo reservado en `layout.rs` o un buffer prealocado por worker con capacidad máxima acotada.
- En web workers, reusar buffers/arrays transferidos o mantener pool de `Uint32Array`.

**Riesgo:** el layout fijo requiere límite máximo de intents por chunk/tick; si se excede, hay que definir fallback seguro.

## 6. Pool de hilos persistente nativo (medio impacto en ticks pequeños, medio)

**Problema:** `NativeScheduler` crea hilos por fase.

**Idea:** mantener N workers vivos y enviarles trabajo por fase.

**Implementación posible:**
- Crear pool al iniciar runtime con `worker_threads`.
- Usar canales lock-free/SPSC o MPSC simple solo para dispatch de fase (fuera del hot loop de vóxeles), o atómicos + condición de parqueo.
- Mantener la misma semántica: barrera al final de fase, sin escribir vóxeles compartidos.
- Comparar con el benchmark `scheduler_bench`.

**Riesgo:** complejidad de sincronización; no meter locks en el hot loop.

## 7. SIMD / wasm-opt / features de target (bajo-medio impacto, bajo)

**Problema:** web build no usa `wasm-opt` y no habilita `simd128`; nativo depende de flags del compilador.

**Idea:** exprimir optimizaciones del compilador/runtime.

**Implementación posible:**
- Nativo: builds de release con `RUSTFLAGS="-C target-cpu=native"` para benchmarks locales/distribución dirigida.
- Web: agregar paso `wasm-opt -O3` (o `-Oz` si importa tamaño) tras `wasm-bindgen` en workflow y local.
- Evaluar `+simd128` para wasm32 (`RUSTFLAGS="-C target-feature=+simd128"`) si los navegadores objetivo lo soportan.
- Medir antes/después; no asumir mejora.

**Riesgo:** `simd128` excluye navegadores viejos; `target-cpu=native` no es portable.

## 8. Web sin SAB: ownership persistente + halos (alto impacto web, alto)

**Problema:** el prototipo actual copia el buffer de materiales a cada worker por fase.

**Idea:** cada worker posee sus chunks en su memoria WASM; solo intercambia halos de 1 celda e intents.

**Implementación posible:**
- Bootstrap: main asigna partición de chunks y envía datos iniciales una vez.
- Cada fase: main/vecino envía halos de borde (1 voxel) de chunks adyacentes; worker simula; devuelve intents como `ArrayBuffer` transferible.
- Edits/brush/clear: rutear al worker dueño del chunk afectado.
- Mantener `WasmCoordinator` como autoridad de epochs/barreras.

**Riesgo:** complejidad alta; el intercambio de halos puede seguir costando si hay mucha frontera activa. Medir antes de escalar workers.

## Orden sugerido

1. **Dormir chunks estables**: bajo riesgo, beneficio directo en sim y render.
2. **wasm-opt / flags de build**: fácil, bajo riesgo.
3. **Frustum culling por chunk**: fácil, mejora render.
4. **Reuso de uploads/buffers GPU**: mejora frames con pocos cambios.
5. **Greedy meshing**: gran impacto, pero toca formato GPU.
6. **Outbox/pool persistente**: optimizaciones de CPU.
7. **Ownership+halos web**: necesario para que multihilo web supere monohilo sin SAB.