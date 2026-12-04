# UI de materiales e inventario

Documento de diseño de la UI de inventario/hotbar/creador de materiales para Sand3D.

Estado: **propuesta de diseño** (no implementada todavía). La hotbar básica ya existe en código; este documento describe la evolución objetivo.

## Objetivos

- Inventario visual estilo "Minecraft creativo" para materiales.
- Hotbar de 9 slots configurable por drag & drop.
- Edición de materiales desde la propia UI (crear/editar/eliminar).
- Mismo modelo de UI compartido para nativo (`sand3d-app`) y web (`sand3d-web`).

## Principios

- La simulación no cambia: la UI solo usa la API existente de `SandRuntime`/`World`/`MaterialRegistry`.
- `sand3d-core` no conoce la UI.
- Los bindings de hotbar son estado de cliente (app/UI), no estado del núcleo.
- El inventario se abre como overlay y pausa la simulación mientras está abierto.

## Vista 1: Inventario (estilo creativo)

```text
┌──────────────────────────── Inventario / Materiales ────────────────────────────┐
│ [Buscar material...]                                      [ + Nuevo material ]  │
│                                                                                 │
│  ┌──────┐ ┌──────┐ ┌──────┐ ┌──────┐ ┌──────┐ ┌──────┐ ┌──────┐  ▲              │
│  │ ████ │ │ ████ │ │ ████ │ │ ████ │ │ ████ │ │      │ │      │  █              │
│  │ sand │ │ wall │ │ grav │ │water │ │smoke │ │      │ │      │  █              │
│  │ #1   │ │ #2   │ │ #3   │ │ #4   │ │ #5   │ │      │ │      │  ░              │
│  └──────┘ └──────┘ └──────┘ └──────┘ └──────┘ └──────┘ └──────┘  ░              │
│  ┌──────┐ ┌──────┐ ┌──────┐ ┌──────┐ ┌──────┐ ┌──────┐ ┌──────┐  ░              │
│  │ ...  │ │ ...  │ │ ...  │ │ ...  │ │ ...  │ │ ...  │ │ ...  │  ▼              │
│  └──────┘ └──────┘ └──────┘ └──────┘ └──────┘ └──────┘ └──────┘                 │
│     ^ click izq: seleccionar / arrastrar a hotbar                               │
│     ^ click der sobre un item: menú contextual                                  │
│        ┌──────────┐                                                             │
│        │ Editar   │                                                             │
│        │ Duplicar │                                                             │
│        │ Eliminar │ (deshabilitado si es built-in)                              │
│        └──────────┘                                                             │
│                                                                                 │
│ Hotbar (soltar acá para asignar)                                                │
│ ┌────────┐ ┌────────┐ ┌────────┐ ┌────────┐ ┌────────┐      ┌────────┐          │
│ │1 █ sand│ │2 █ wall│ │3 █water│ │4 vacío │ │5 vacío │ ...  │9 vacío │          │
│ └────────┘ └────────┘ └────────┘ └────────┘ └────────┘      └────────┘          │
└─────────────────────────────────────────────────────────────────────────────────┘
```

### Interacciones del inventario

- **Click izquierdo** en una celda: selecciona el material activo para colocar.
- **Arrastrar** una celda a un slot de hotbar: asigna ese material al slot.
- **Click derecho** en una celda: abre menú contextual.
- **Menú contextual**:
  - `Editar`: abre el editor del material.
  - `Duplicar`: crea un borrador nuevo basado en el material.
  - `Eliminar`: solo para materiales custom (los built-in no se pueden borrar).
- **Buscar**: filtra por nombre/id (opcional en MVP, útil si crece la lista).
- **Scroll**: la grilla de materiales tiene barra de desplazamiento vertical (y responde a la rueda) cuando hay más materiales que los visibles.

## Vista 2: Editor de material

Al elegir `Editar` o `Nuevo material`, la misma pantalla pasa a modo edición.

```text
┌──────────────────────────── Editar material ────────────────────────────┐
│ [← Volver al inventario]                                                │
│                                                                         │
│ Nombre:   [ water                 ]     ID: 4 (custom)                  │
│ Color:    ████   R [ 70]  G [130]  B [220]  A [200]                     │
│ Densidad: [ 30 ]                                                        │
│                                                                         │
│ Kernel: [ Liquid ▼ ]   (Static / Powder / Liquid / Gas / Personalizado) │
│ (si cambiás cualquier celda, pasa a "Personalizado")                    │
│                                                                         │
│   Y = +1 (arriba)           Y = 0 (medio)           Y = -1 (abajo)      │
│   z-1   z0   z+1            z-1   z0   z+1           z-1   z0   z+1     │
│  ┌────┬────┬────┐         ┌────┬────┬────┐         ┌────┬────┬────┐     │
│x-│ [0]│ [0]│ [0]│       x-│ [0]│ [3]│ [0]│       x-│ [0]│ [2]│ [0]│     │
│  ├────┼────┼────┤         ├────┼────┼────┤         ├────┼────┼────┤     │
│x0│ [0]│ [0]│ [0]│       x0│ [3]│ ██ │ [3]│       x0│ [2]│ [1]│ [2]│     │
│  ├────┼────┼────┤         ├────┼────┼────┤         ├────┼────┼────┤     │
│x+│ [0]│ [0]│ [0]│       x+│ [0]│ [3]│ [0]│       x+│ [0]│ [2]│ [0]│     │
│  └────┴────┴────┘         └────┴────┴────┘         └────┴────┴────┘     │
│                            (██ = centro fijo)                           │
│                                                                         │
│ Cada celda es editable: 0 = no mover, 1..255 = prioridad (menor primero)│
│                                                                         │
│ [Guardar cambios]   [Crear nuevo]   [Eliminar]   [Volver]               │
└─────────────────────────────────────────────────────────────────────────┘
```

### Comportamiento del editor

- **Nombre**: texto libre (no vacío).
- **Color**: RGBA editable; la preview usa el color resultante.
- **Densidad**: `0..255`.
- **Kernel**: 3 capas de 3x3 (total 3x3x3 = 27 celdas).
  - El centro es el propio voxel y no se edita.
  - Cada celda editable contiene una prioridad `0..255`.
  - `0` = no se mueve hacia esa celda.
  - `1..255` = prioridad de intento (menor valor = se prueba antes).
- **Preset**:
  - Seleccionar `Static/Powder/Liquid/Gas` precarga las 27 celdas.
  - Editar manualmente cualquier celda cambia el preset a `Personalizado`.
- **Acciones**:
  - `Guardar cambios`: aplica `update_material`.
  - `Crear nuevo`: aplica `create_material` con el borrador.
  - `Eliminar`: aplica `remove_material` (solo custom).
  - `Volver`: regresa al grid sin aplicar cambios no guardados.

## Hotbar

La hotbar pasa de "slots automáticos por registro" a **9 slots configurables**.

```text
┌──────────────────────────────── Hotbar (HUD) ────────────────────────────────┐
│ Materiales  [1 █ sand] [2 █ wall] [3 █ water] [4 vacío] ... [9 vacío]  Brocha │
│                                                                      [- 16 +] │
└───────────────────────────────────────────────────────────────────────────────┘
```

### Reglas de hotbar

- 9 slots: `[Option<MaterialId>; 9]`.
- Inicialización por defecto: primeros materiales no vacíos del registro.
- `1-9`: selecciona slot.
- Rueda: cicla slots (preferentemente no vacíos).
- Click en slot: selecciona.
- Arrastrar material desde inventario al slot: asigna material.
- Si se elimina un material asignado: el slot queda vacío.
- Click izquierdo del mouse: borra (`Empty`). Click derecho: coloca el material del slot seleccionado.

## Modelo de datos UI (propuesto)

```rust
pub struct MaterialEntry {
    pub id: u8,
    pub name: String,
    pub color: [u8; 4],
    pub density: u8,
    pub is_builtin: bool,
    pub kernel: [[u8; 27]; 1], // o MovementKernel serializable para UI
}

pub struct MaterialDraft {
    pub name: String,
    pub color: [u8; 4],
    pub density: u8,
    pub kernel: [u8; 27], // 3x3x3, índice canónico de MovementKernel
    pub preset: KernelPreset, // Static/Powder/Liquid/Gas/Custom
}

pub struct HotbarState {
    pub slots: [Option<u8>; 9],
    pub selected: usize,
}

pub enum InventoryView {
    Grid,
    Edit { material_id: Option<u8> },
}
```

Nota: los tipos reales deben alinearse con `Material`/`MovementKernel`/`MaterialDefinition` del core; este bloque es orientativo.

## Mapeo a API existente

| Acción UI | API runtime/world |
|---|---|
| Listar materiales | `world.materials().iter()` |
| Seleccionar material | estado UI local + `Material::from_u8(id)` |
| Crear material | `runtime.create_material(MaterialDefinition)` |
| Editar material | `runtime.update_material(material, definition)` |
| Eliminar material | `runtime.remove_material(material)` |
| Refrescar hotbar | estado local; limpiar slots que apunten a material inexistente |

## Criterios de aceptación

- El inventario muestra todos los materiales registrados con su color y nombre.
- Se puede asignar un material a cualquier slot de hotbar arrastrando.
- Click derecho abre menú contextual con `Editar`/`Duplicar`/`Eliminar`.
- El editor precarga presets y cambia a `Personalizado` al editar una celda.
- Guardar/crear/eliminar actualiza inventario y hotbar sin romper la simulación.
- Nativo y web usan la misma UI compartida.
