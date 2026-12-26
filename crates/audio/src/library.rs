use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Once;

const LIBRARY_ENV: &str = "ZESTLOOPS_JACK_LIBRARY";
const SERVER_ENV: &str = "JACK_DEFAULT_SERVER";

pub fn load() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        let server = std::env::var(SERVER_ENV).unwrap_or_else(|_| "default".into());
        let socket = PathBuf::from(format!("/dev/shm/jack_{server}_{}_0", unsafe { libc::getuid() }));
        let named = std::env::var_os(LIBRARY_ENV).map(PathBuf::from);
        let folders = [format!("/usr/lib/{}-linux-gnu", std::env::consts::ARCH), "/usr/lib64".into(), "/usr/lib".into()];
        let places = folders.iter().map(|f| Path::new(f).join("pipewire-0.3/jack/libjack.so.0"));
        let places = named.into_iter().chain(places);
        if let Some(path) = choose(&socket, places) {
            open(&path);
        }
    });
}

fn choose(server: &Path, places: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    if UnixStream::connect(server).is_ok() {
        return None;
    }
    places.into_iter().find(|p| p.is_file())
}

fn open(path: &Path) {
    let Ok(name) = CString::new(path.as_os_str().as_bytes()) else { return };
    if unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_LAZY) }.is_null() {
        log::warn!("{} cannot be used", path.display());
    } else {
        log::info!("Using {}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn pipewires_library_is_taken_unless_a_jack_server_runs() {
        let folder = std::env::temp_dir().join(format!("zestloops-library-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (socket, library) = (folder.join("socket"), folder.join("libjack.so.0"));
        let places = || [folder.join("missing"), library.clone()];

        assert_eq!(choose(&socket, places()), None);
        std::fs::write(&library, "").unwrap();
        assert_eq!(choose(&socket, places()), Some(library.clone()));

        let server = UnixListener::bind(&socket).unwrap();
        assert_eq!(choose(&socket, places()), None);
        drop(server);
        assert_eq!(choose(&socket, places()), Some(library.clone()));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
