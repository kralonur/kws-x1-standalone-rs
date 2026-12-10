//! Thin WebAssembly bindings over [`log_viewer::storage`] for the browser
//! Charging Log & Snapshot Viewer.

use log_viewer::storage::{self, Archive};
use serde::Serialize;
use wasm_bindgen::prelude::*;

fn to_js_err(err: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&err.to_string())
}

fn to_js_value<T: Serialize>(value: &T) -> Result<JsValue, JsValue> {
    serde_wasm_bindgen::to_value(value).map_err(to_js_err)
}

/// Parsed `STORAGE.BIN` archive held inside WASM memory.
#[wasm_bindgen]
pub struct StorageViewer {
    archive: Archive,
}

#[wasm_bindgen]
impl StorageViewer {
    /// Parse a meter's `STORAGE.BIN` bytes.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8]) -> Result<StorageViewer, JsValue> {
        let archive = Archive::parse(bytes).map_err(to_js_err)?;
        Ok(StorageViewer { archive })
    }

    /// Return storage sector overview, snapshots metadata/text, and log sessions.
    pub fn summary(&self) -> Result<JsValue, JsValue> {
        to_js_value(&self.archive.summary())
    }

    /// Return lossless WebP bytes for snapshot `index` (screen view or tall full view).
    pub fn snapshot_webp(&mut self, index: usize, full: bool) -> Result<Vec<u8>, JsValue> {
        self.archive.snapshot_webp(index, full).map_err(to_js_err)
    }

    /// Return structured VI extrema rows for a session.
    pub fn vi_rows(&self, session: u32) -> Result<JsValue, JsValue> {
        let rows = self.archive.vi_rows(session).unwrap_or(&[]);
        to_js_value(&rows)
    }

    /// Return grouped and decoded PD packets for a session.
    pub fn pd_packets(&self, session: u32) -> Result<JsValue, JsValue> {
        let packets = self.archive.pd_packets(session).unwrap_or(&[]);
        to_js_value(&packets)
    }

    /// Return raw PD CSV rows for a session.
    pub fn pd_rows(&self, session: u32) -> Result<JsValue, JsValue> {
        let rows = self.archive.pd_rows(session).unwrap_or(&[]);
        to_js_value(&rows)
    }

    /// Return the exact CSV text for a session file (e.g. `VI000102.CSV`).
    pub fn csv_text(&self, filename: &str) -> Result<String, JsValue> {
        self.archive
            .csv_text(filename)
            .map(str::to_owned)
            .ok_or_else(|| JsValue::from_str("CSV file not found"))
    }
}

/// Standalone parser for a single dropped `VIxxxx02.CSV` file.
#[wasm_bindgen]
pub fn parse_vi_csv_file(text: &str) -> Result<JsValue, JsValue> {
    to_js_value(&storage::parse_vi_csv(text))
}

/// Standalone parser for a single dropped `PDxxxx01.CSV` file.
#[wasm_bindgen]
pub fn parse_pd_csv_file(text: &str) -> Result<JsValue, JsValue> {
    let rows = storage::parse_pd_csv(text);
    let packets = storage::decode_pd_packets(&rows);
    to_js_value(&packets)
}
