//! Código máquina de ARM64: escribirlo y ejecutarlo.
//!
//! [`Assembler`] convierte instrucciones en números, sin ejecutar nada: es código corriente y seguro. [`Space`] las copia en memoria ejecutable y salta a ellas,
//! que es lo único delicado. No sabe para qué se usa; de eso se encarga `faro-js`.
//!
//! ```
//! use faro_native::{Assembler, Space, X};
//!
//! // Donde no se puede ejecutar código recién escrito no hay sitio, y quien lo pide tiene que saber seguir sin él.
//! if let Some(mut space) = Space::new() {
//!     let mut asm = Assembler::new();
//!     asm.add_x(X(0), X(0), X(1));
//!     asm.ret();
//!     let at = space.add(&asm.finish(0)).unwrap();
//!     // SAFETY: suma dos números y vuelve: no toca la memoria.
//!     assert_eq!(unsafe { Space::enter(at, 40, 2) }, 42);
//! }
//! ```

mod assembler;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod memory;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
#[path = "other.rs"]
mod memory;

pub use assembler::{Assembler, Cond, D, Label, SP, X, XZR};
pub use memory::Space;
