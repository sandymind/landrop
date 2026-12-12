//! SHA-256 (ring, dioptimalkan dengan assembly) yang dihitung di thread terpisah, sehingga
//! berjalan paralel dengan baca/tulis disk & jaringan dan tidak memperlambat transfer.

use std::sync::mpsc::{sync_channel, SyncSender};
use std::thread::JoinHandle;

pub struct Sha256 {
    tx: Option<SyncSender<Vec<u8>>>,
    worker: Option<JoinHandle<String>>,
}

impl Sha256 {
    pub fn new() -> Self {
        let (tx, rx) = sync_channel::<Vec<u8>>(4); // maks. ~4 MB antre
        let worker = std::thread::spawn(move || {
            let mut c = ring::digest::Context::new(&ring::digest::SHA256);
            for v in rx {
                c.update(&v);
            }
            crate::state::hex(c.finish().as_ref())
        });
        Sha256 { tx: Some(tx), worker: Some(worker) }
    }

    pub fn update(&mut self, data: &[u8]) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(data.to_vec());
        }
    }

    pub fn hex(mut self) -> String {
        self.tx.take();
        self.worker.take().and_then(|w| w.join().ok()).unwrap_or_default()
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        self.tx.take();
    }
}
