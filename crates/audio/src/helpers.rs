use std::ffi::{CStr, c_int, c_void};
use std::sync::Arc;
use std::time::Duration;

use jack::Client;
use jack_sys as j;

pub trait Help: Send + Sync + 'static {
    fn help(&self);
    fn close(&self);
}

pub struct Helpers {
    pub count: usize,
    pub crew: Arc<dyn Help>,
}

type Start = extern "C" fn(*mut c_void) -> *mut c_void;
type Create = unsafe extern "C" fn(*mut j::jack_client_t, *mut libc::pthread_t, c_int, c_int, Start, *mut c_void) -> c_int;
type Stop = unsafe extern "C" fn(*mut j::jack_client_t, libc::pthread_t) -> c_int;
type ThreadId = unsafe extern "C" fn(*mut j::jack_client_t) -> libc::pthread_t;

const TRIES: usize = 40;
const BELOW: c_int = 6;

struct Library {
    create: Create,
    stop: Stop,
    thread_id: ThreadId,
}

impl Library {
    fn find() -> Option<Self> {
        let library = unsafe { libc::dlopen(c"libjack.so.0".as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD) };
        if library.is_null() {
            return None;
        }
        let get = |name: &CStr| Some(unsafe { libc::dlsym(library, name.as_ptr()) }).filter(|f| !f.is_null());
        let (create, stop) = (get(c"jack_client_create_thread")?, get(c"jack_client_stop_thread")?);
        let thread_id = get(c"jack_client_thread_id")?;
        unsafe {
            Some(Self {
                create: std::mem::transmute::<*mut c_void, Create>(create),
                stop: std::mem::transmute::<*mut c_void, Stop>(stop),
                thread_id: std::mem::transmute::<*mut c_void, ThreadId>(thread_id),
            })
        }
    }

    fn priority(&self, client: &Client) -> Option<c_int> {
        let thread = unsafe { (self.thread_id)(client.raw()) };
        let read = || {
            let (mut policy, mut param) = (0, libc::sched_param { sched_priority: 0 });
            let failed = thread == 0 || unsafe { libc::pthread_getschedparam(thread, &mut policy, &mut param) } != 0;
            let is_real_time = matches!(policy & !libc::SCHED_RESET_ON_FORK, libc::SCHED_FIFO | libc::SCHED_RR);
            (!failed && is_real_time).then_some((param.sched_priority - BELOW).max(1))
        };
        (0..TRIES).find_map(|_| {
            read().or_else(|| {
                std::thread::sleep(Duration::from_millis(5));
                None
            })
        })
    }
}

extern "C" fn enter(crew: *mut c_void) -> *mut c_void {
    let crew = unsafe { Box::from_raw(crew as *mut Arc<dyn Help>) };
    crew.help();
    std::ptr::null_mut()
}

pub struct HelperThreads {
    crew: Arc<dyn Help>,
    library: Library,
    threads: Vec<libc::pthread_t>,
}

impl HelperThreads {
    pub fn start(client: &Client, helpers: Helpers) -> Option<Self> {
        let library = Library::find()?;
        let Some(priority) = library.priority(client) else {
            log::info!("The audio thread has no real-time priority: one core is used");
            return None;
        };
        let mut threads = Vec::new();
        for _ in 0..helpers.count {
            let crew = Box::into_raw(Box::new(helpers.crew.clone())) as *mut c_void;
            let mut thread: libc::pthread_t = unsafe { std::mem::zeroed() };
            if unsafe { (library.create)(client.raw(), &mut thread, priority, 1, enter, crew) } != 0 {
                drop(unsafe { Box::from_raw(crew as *mut Arc<dyn Help>) });
                break;
            }
            threads.push(thread);
        }
        log::info!("{} helper threads with priority {priority}", threads.len());
        Some(Self { crew: helpers.crew, library, threads })
    }

    pub fn stop(self, client: &Client) {
        self.crew.close();
        for thread in self.threads {
            unsafe { (self.library.stop)(client.raw(), thread) };
        }
    }
}
