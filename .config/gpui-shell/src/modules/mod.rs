//! Módulos de la barra. Cada uno es su propia entidad GPUI que se actualiza sola
//! (cx.spawn) y solo se redibuja cuando cambia su estado.
//!
//! Fase 1: reloj y lanzador reales; el resto son marcadores hasta la fase 2.

pub mod clock;
pub mod launcher;
pub mod placeholder;
