//! La barra de menús y sus órdenes.

use super::*;

/// Las órdenes de los menús.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub(super) enum Order {
    NewTab = 1,
    CloseTab,
    ReopenTab,
    Address,
    Capture,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    FindNext,
    FindPrevious,
    Reload,
    Bigger,
    Smaller,
    NormalSize,
    Source,
    Tools,
    FullScreen,
    Back,
    Forward,
    Home,
    History,
    Bookmark,
    NextTab,
    PreviousTab,
}

pub(super) const SHIFT: faro_window::Modifiers =
    faro_window::Modifiers { shift: true, control: false, option: false, command: false };
pub(super) const OPTION: faro_window::Modifiers =
    faro_window::Modifiers { shift: false, control: false, option: true, command: false };
pub(super) const CONTROL: faro_window::Modifiers =
    faro_window::Modifiers { shift: false, control: true, option: false, command: false };
pub(super) const PLAIN: faro_window::Modifiers =
    faro_window::Modifiers { shift: false, control: false, option: false, command: false };

pub(super) type Entry = Option<(&'static str, Order, char, faro_window::Modifiers)>;

pub(super) const MENUS: &[(&str, &[Entry])] = &[
    (
        "Archivo",
        &[
            Some(("Pestaña nueva", Order::NewTab, 't', PLAIN)),
            Some(("Reabrir la pestaña cerrada", Order::ReopenTab, 't', SHIFT)),
            Some(("Abrir una dirección…", Order::Address, 'l', PLAIN)),
            None,
            Some(("Cerrar la pestaña", Order::CloseTab, 'w', PLAIN)),
            Some(("Guardar una captura…", Order::Capture, 's', SHIFT)),
        ],
    ),
    (
        "Edición",
        &[
            Some(("Deshacer", Order::Undo, 'z', PLAIN)),
            Some(("Rehacer", Order::Redo, 'z', SHIFT)),
            None,
            Some(("Cortar", Order::Cut, 'x', PLAIN)),
            Some(("Copiar", Order::Copy, 'c', PLAIN)),
            Some(("Pegar", Order::Paste, 'v', PLAIN)),
            Some(("Seleccionar todo", Order::SelectAll, 'a', PLAIN)),
            None,
            Some(("Buscar en la página…", Order::Find, 'f', PLAIN)),
            Some(("Buscar el siguiente", Order::FindNext, 'g', PLAIN)),
            Some(("Buscar el anterior", Order::FindPrevious, 'g', SHIFT)),
        ],
    ),
    (
        "Visualización",
        &[
            Some(("Recargar", Order::Reload, 'r', PLAIN)),
            None,
            Some(("Ampliar", Order::Bigger, '+', PLAIN)),
            Some(("Reducir", Order::Smaller, '-', PLAIN)),
            Some(("Tamaño real", Order::NormalSize, '0', PLAIN)),
            Some(("Pantalla completa", Order::FullScreen, 'f', CONTROL)),
            None,
            Some(("Código fuente", Order::Source, 'u', OPTION)),
            Some(("Inspector", Order::Tools, 'i', OPTION)),
        ],
    ),
    (
        "Historial",
        &[
            Some(("Atrás", Order::Back, '[', PLAIN)),
            Some(("Adelante", Order::Forward, ']', PLAIN)),
            Some(("Inicio", Order::Home, 'h', SHIFT)),
            None,
            Some(("Mostrar el historial", Order::History, 'y', PLAIN)),
            Some(("Añadir o quitar el marcador", Order::Bookmark, 'd', PLAIN)),
        ],
    ),
    (
        "Pestaña",
        &[
            Some(("Pestaña siguiente", Order::NextTab, ']', SHIFT)),
            Some(("Pestaña anterior", Order::PreviousTab, '[', SHIFT)),
        ],
    ),
];

pub(super) fn order(id: u32) -> Option<Order> {
    MENUS.iter().flat_map(|(_, items)| items.iter().flatten()).map(|item| item.1).find(|order| *order as u32 == id)
}

pub(super) fn menus() -> Vec<Menu> {
    let item = |entry: &Entry| {
        entry.map(|(title, order, key, modifiers)| MenuItem {
            title: title.to_owned(),
            id: order as u32,
            shortcut: Some((key, modifiers)),
        })
    };
    MENUS
        .iter()
        .map(|(title, items)| Menu { title: (*title).to_owned(), items: items.iter().map(item).collect() })
        .collect()
}
