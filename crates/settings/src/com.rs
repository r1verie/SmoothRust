//! COM and WinRT on worker threads: see `winrust_common::com`.
pub use winrust_common::com::hold_mta;

#[cfg(test)]
#[test]
fn a_cached_factory_outlives_the_thread_that_made_it() {
    use windows::{Data::Json::JsonObject, Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx}};
    for _ in 0..3 {
        std::thread::spawn(|| {
            assert!(hold_mta());
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() }; // its apartment ends with the thread
            JsonObject::Parse(&"{}".into()).unwrap();
        })
        .join()
        .unwrap();
    }
}
