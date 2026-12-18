//! Freefall's desktop interface for Linux and Windows, after the Mac app:
//! the panel (ask, modes, the current task with its steps), onboarding and
//! settings. The OS clients feed it [`freefall_client_core::ui::UiEvent`]s and
//! act on its [`model::Action`]s.

pub mod model;
pub mod panel;
