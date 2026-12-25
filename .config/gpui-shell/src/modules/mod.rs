//! Módulos de la barra. Cada uno es su propia entidad GPUI que se actualiza sola
//! (ver crate::source) y solo se redibuja cuando cambia su estado.

pub mod audio;
pub mod bluetooth;
pub mod calendar;
pub mod clock;
pub mod launcher;
pub mod system;
pub mod tray;
pub mod workspaces;
