#![no_std]
#![no_main]

// OVMF test payload. COM1, 115200 baud, 8N1. No firmware or disk writes.
unsafe fn out(port:u16,value:u8){
    core::arch::asm!("out dx, al",in("dx")port,in("al")value,options(nomem,nostack));
}
#[no_mangle]
pub extern "efiapi" fn efi_main(_image:usize,_table:usize)->usize{
    // SAFETY: executed only in the x86-64 guest with an emulated UART.
    unsafe {
        out(0x3f9,0);out(0x3fb,0x80);out(0x3f8,1);out(0x3f9,0);
        out(0x3fb,3);out(0x3fa,7);out(0x3fc,3);
        for &byte in concat!("\r\nBITPOUR_BOOT_OK ",env!("FIXTURE_ID"),"\r\n").as_bytes(){
            loop {
                let status:u8;
                core::arch::asm!("in al, dx",in("dx")0x3fdu16,out("al")status,options(nomem,nostack));
                if status&32!=0 {break}
            }
            out(0x3f8,byte);
        }
    }
    loop{core::hint::spin_loop()}
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo)->!{loop{core::hint::spin_loop()}}
