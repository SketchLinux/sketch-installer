//! The Sketch Linux installer, without its screens: the choices and their
//! rules, the generated host files, the probes of the machine, the backends
//! that act on it, and the install steps.

pub mod backend;
pub mod error;
pub mod helper;
pub mod hostgen;
pub mod hostnix;
pub mod install;
pub mod log;
pub mod model;
pub mod nm;
pub mod probe;
pub mod secret;
