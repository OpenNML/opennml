//! Test helpers: one graphics device without a window per test process.
//!
//! Corpus tests run in parallel on all test threads. With a device per test, dozens of devices are created, used and
//! dropped at the same time; the shared device keeps it at one per process.

use std::sync::OnceLock;

use crate::{BackendChoice, headless_device};

/// Handles of the one device of this process, opened at the first call ([`BackendChoice::Auto`]); `None` without a
/// usable graphics card (also on every later call). Uncaptured errors are only logged, as on every device of
/// [`headless_device`]: a validation error of one test does not fail another.
pub fn shared_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    static DEVICE: OnceLock<Option<(wgpu::Device, wgpu::Queue)>> = OnceLock::new();
    let shared = DEVICE.get_or_init(|| {
        let (device, queue, _) = headless_device(BackendChoice::Auto).ok()?;
        Some((device, queue))
    });
    if let Some((device, queue)) = shared {
        // The queue keeps written buffers and textures until the next submission, and most tests never submit: without
        // this, the resources of finished tests would pile up.
        queue.submit([]);
        let _ = device.poll(wgpu::PollType::Poll);
    }
    shared.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_threads_get_the_same_device() {
        let opened: Vec<_> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..8).map(|_| s.spawn(shared_device)).collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        if opened[0].is_none() {
            eprintln!("no GPU: no thread may get a device");
        }
        assert!(opened.iter().all(|o| *o == opened[0]));
    }
}
