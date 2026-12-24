//! Loads web images once and keeps them on disk, so later starts don't download them again.

use crate::store;
use eframe::egui::Context;
use eframe::egui::load::{Bytes, BytesLoadResult, BytesLoader, BytesPoll, LoadError};
use reqwest::blocking::Client;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

enum Entry {
    Pending,
    Ready(Bytes),
    Failed(String),
}

type Cache = Arc<Mutex<HashMap<String, Entry>>>;

pub struct DiskImages {
    cache: Cache,
    jobs: Mutex<Sender<(String, Context)>>,
}

impl DiskImages {
    pub fn new(http: Client) -> Self {
        let cache = Cache::default();
        let (jobs, queue) = channel();
        let queue = Arc::new(Mutex::new(queue));
        for _ in 0..6 {
            let (cache, queue, http) = (cache.clone(), queue.clone(), http.clone());
            std::thread::spawn(move || work(&cache, &queue, &http));
        }
        Self { cache, jobs: Mutex::new(jobs) }
    }
}

fn work(cache: &Cache, queue: &Mutex<Receiver<(String, Context)>>, http: &Client) {
    loop {
        let job = queue.lock().unwrap_or_else(|e| e.into_inner()).recv();
        let Ok((url, ctx)) = job else { return };
        let saved = store::image_path(&url).and_then(|p| std::fs::read(p).ok()).filter(|b| !b.is_empty());
        let entry = match saved {
            Some(bytes) => Entry::Ready(bytes.into()),
            None => match http.get(&url).send().and_then(|r| r.error_for_status()).and_then(|r| r.bytes()) {
                Ok(bytes) => {
                    store::save_image(&url, &bytes);
                    Entry::Ready(bytes.to_vec().into())
                }
                Err(e) => Entry::Failed(e.to_string()),
            },
        };
        cache.lock().unwrap_or_else(|e| e.into_inner()).insert(url, entry);
        ctx.request_repaint();
    }
}

impl BytesLoader for DiskImages {
    fn id(&self) -> &str {
        "rsdeck::DiskImages"
    }

    fn load(&self, ctx: &Context, uri: &str) -> BytesLoadResult {
        if !uri.starts_with("https://") {
            return Err(LoadError::NotSupported);
        }
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        match cache.get(uri) {
            Some(Entry::Ready(bytes)) => Ok(BytesPoll::Ready { size: None, bytes: bytes.clone(), mime: None }),
            Some(Entry::Failed(e)) => Err(LoadError::Loading(e.clone())),
            Some(Entry::Pending) => Ok(BytesPoll::Pending { size: None }),
            None => {
                cache.insert(uri.to_owned(), Entry::Pending);
                let _ = self.jobs.lock().unwrap_or_else(|e| e.into_inner()).send((uri.to_owned(), ctx.clone()));
                Ok(BytesPoll::Pending { size: None })
            }
        }
    }

    fn forget(&self, uri: &str) {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).remove(uri);
    }

    fn forget_all(&self) {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn byte_size(&self) -> usize {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.values().map(|e| if let Entry::Ready(b) = e { b.len() } else { 0 }).sum()
    }
}
