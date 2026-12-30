//! The Wasm twin of guards.luau, plus the hostile cases.
#![no_std]
mod speed;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

const MAX: usize = 10_000;
static mut COLUMNS: [[f32; 5]; MAX] = [[0.0; 5]; MAX];
static mut TOTAL: u32 = 0;

#[link(wasm_import_module = "host")]
unsafe extern "C" {
    fn get(i: u32, field: u32) -> f32;
    fn set(i: u32, field: u32, v: f32);
}

fn step(x: f32, z: f32, mut alert: f32, px: f32, pz: f32) -> [f32; 5] {
    let (dx, dz) = (px - x, pz - z);
    let d2 = dx * dx + dz * dz;
    let (vx, vz);
    if d2 < 100.0 && d2 > 0.01 {
        let s = speed::SPEED / sqrt(d2);
        (vx, vz) = (dx * s, dz * s);
        if alert == 0.0 {
            unsafe { TOTAL += 1 };
        }
        alert = 1.0;
    } else {
        (vx, vz) = (-z * 0.1, x * 0.1);
        alert = 0.0;
    }
    [x + vx / 60.0, z + vz / 60.0, vx, vz, alert]
}

fn sqrt(x: f32) -> f32 {
    core::arch::wasm32::f32x4_extract_lane::<0>(core::arch::wasm32::f32x4_sqrt(core::arch::wasm32::f32x4_splat(x)))
}

#[unsafe(no_mangle)]
pub extern "C" fn columns() -> *mut [f32; 5] {
    (&raw mut COLUMNS).cast()
}

#[unsafe(no_mangle)]
pub extern "C" fn tick(n: u32, px: f32, pz: f32) {
    let c = unsafe { core::slice::from_raw_parts_mut(columns(), n as usize) };
    for e in c {
        *e = step(e[0], e[1], e[4], px, pz);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn tick_calls(n: u32, px: f32, pz: f32) {
    for i in 0..n {
        unsafe {
            let out = step(get(i, 0), get(i, 1), get(i, 4), px, pz);
            for (f, v) in out.into_iter().enumerate() {
                set(i, f as u32, v);
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn save() -> u32 {
    unsafe { TOTAL }
}

#[unsafe(no_mangle)]
pub extern "C" fn load(v: u32) {
    unsafe { TOTAL = v }
}

#[unsafe(no_mangle)]
pub extern "C" fn spin() {
    loop {
        unsafe { core::ptr::read_volatile(&raw const TOTAL) };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bomb() {
    while core::arch::wasm32::memory_grow(0, 64) != usize::MAX {}
    core::arch::wasm32::unreachable()
}

#[unsafe(no_mangle)]
pub extern "C" fn crash() {
    core::arch::wasm32::unreachable()
}
