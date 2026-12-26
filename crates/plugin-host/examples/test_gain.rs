use std::ffi::{c_char, c_int, c_ulong, c_void};
use std::ptr::null_mut;

#[repr(C)]
struct Hint {
    kind: c_int,
    low: f32,
    high: f32,
}

type Handle = *mut c_void;

#[repr(C)]
pub struct Descriptor {
    id: c_ulong,
    label: *const c_char,
    properties: c_int,
    name: *const c_char,
    maker: *const c_char,
    copyright: *const c_char,
    port_count: c_ulong,
    ports: *const c_int,
    port_names: *const *const c_char,
    hints: *const Hint,
    data: *mut c_void,
    instantiate: extern "C" fn(*const Descriptor, c_ulong) -> Handle,
    connect_port: unsafe extern "C" fn(Handle, c_ulong, *mut f32),
    activate: Option<extern "C" fn(Handle)>,
    run: unsafe extern "C" fn(Handle, c_ulong),
    run_adding: Option<extern "C" fn(Handle, c_ulong)>,
    set_run_adding_gain: Option<extern "C" fn(Handle, f32)>,
    deactivate: Option<extern "C" fn(Handle)>,
    cleanup: unsafe extern "C" fn(Handle),
}

unsafe impl Sync for Descriptor {}

#[repr(transparent)]
struct Shared<T>(T);

unsafe impl<T> Sync for Shared<T> {}

const INPUT: c_int = 1;
const OUTPUT: c_int = 2;
const CONTROL: c_int = 4;
const AUDIO: c_int = 8;
const BOUNDED: c_int = 3;
const DEFAULT_ONE: c_int = 0x240;
const DEFAULT_ZERO: c_int = 0x200;
const DEFAULT_LOW: c_int = 0x40;

static PORTS: [c_int; 7] =
    [INPUT | AUDIO, INPUT | AUDIO, OUTPUT | AUDIO, OUTPUT | AUDIO, INPUT | CONTROL, INPUT | CONTROL, INPUT | CONTROL];
static NAMES: Shared<[*const c_char; 7]> = Shared([
    c"In left".as_ptr(),
    c"In right".as_ptr(),
    c"Out left".as_ptr(),
    c"Out right".as_ptr(),
    c"Gain".as_ptr(),
    c"Crash".as_ptr(),
    c"Tempo".as_ptr(),
]);
const NONE: Hint = Hint { kind: 0, low: 0.0, high: 0.0 };
static HINTS: [Hint; 7] = [
    NONE,
    NONE,
    NONE,
    NONE,
    Hint { kind: BOUNDED | DEFAULT_ONE, low: 0.0, high: 4.0 },
    Hint { kind: BOUNDED | DEFAULT_ZERO, low: 0.0, high: 1.0 },
    Hint { kind: BOUNDED | DEFAULT_LOW, low: 40.0, high: 240.0 },
];

struct Gain {
    ports: [*mut f32; 7],
}

extern "C" fn instantiate(_: *const Descriptor, _: c_ulong) -> Handle {
    Box::into_raw(Box::new(Gain { ports: [null_mut(); 7] })).cast()
}

unsafe extern "C" fn connect_port(handle: Handle, port: c_ulong, data: *mut f32) {
    let gain = unsafe { &mut *handle.cast::<Gain>() };
    gain.ports[port as usize] = data;
}

unsafe extern "C" fn run(handle: Handle, frames: c_ulong) {
    let gain = unsafe { &*handle.cast::<Gain>() };
    let (level, crash) = unsafe { (*gain.ports[4], *gain.ports[5]) };
    if crash > 0.5 {
        std::process::abort();
    }
    for side in 0..2 {
        for i in 0..frames as usize {
            unsafe { *gain.ports[2 + side].add(i) = *gain.ports[side].add(i) * level };
        }
    }
}

unsafe extern "C" fn cleanup(handle: Handle) {
    drop(unsafe { Box::from_raw(handle.cast::<Gain>()) });
}

static DESCRIPTOR: Descriptor = Descriptor {
    id: 990_001,
    label: c"test_gain".as_ptr(),
    properties: 0,
    name: c"Test Gain".as_ptr(),
    maker: c"ZestStepper".as_ptr(),
    copyright: c"MIT".as_ptr(),
    port_count: 7,
    ports: PORTS.as_ptr(),
    port_names: NAMES.0.as_ptr(),
    hints: HINTS.as_ptr(),
    data: null_mut(),
    instantiate,
    connect_port,
    activate: None,
    run,
    run_adding: None,
    set_run_adding_gain: None,
    deactivate: None,
    cleanup,
};

#[unsafe(no_mangle)]
pub extern "C" fn ladspa_descriptor(index: c_ulong) -> *const Descriptor {
    if index == 0 { &DESCRIPTOR } else { std::ptr::null() }
}
