//! Linking the production canvas into a freestanding library requires
//! neither std (which defines its own panic handler) nor a heap allocator.
#![no_std]
extern crate hoop_canvas;
extern crate hoop_domain;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {}
}
