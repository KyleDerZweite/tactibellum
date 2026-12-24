//! Browser-only persistence. Reparse local files with the current reader on startup.
#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (wasm-bindgen)")
)]
use wasm_bindgen::prelude::*;
use web_sys::File;

use tb_domain::{MatchSnapshot, PatchData};
use tb_grbr::{MAX_REPLAY_BYTES, ReplayError};

#[wasm_bindgen(module = "/src/library.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = saveReplay)]
    pub async fn save(key: &str, file: &File) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, js_name = restoreReplays)]
    async fn restore(visit: &js_sys::Function) -> Result<(), JsValue>;
}

pub(crate) async fn load() -> Result<Vec<File>, JsValue> {
    let files = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let output = files.clone();
    let visit = move |_: String, file: File| output.borrow_mut().push(file);
    let callback = Closure::wrap(Box::new(visit) as Box<dyn FnMut(String, File)>);
    restore(callback.as_ref().unchecked_ref()).await?;
    Ok(files.take())
}

pub(crate) fn parse(bytes: &[u8], name: &str) -> Result<MatchSnapshot, String> {
    tb_grbr::parse_replay(bytes, name, Some(PatchData::bundled())).map_err(|e| e.to_string())
}

pub(crate) async fn read(file: &File) -> Result<(String, MatchSnapshot), String> {
    use sha2::{Digest, Sha256};
    if file.size() > MAX_REPLAY_BYTES as f64 {
        return Err(ReplayError::TooLarge.to_string());
    }
    let buf = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|_| "The file could not be read.".to_owned())?;
    let bytes = js_sys::Uint8Array::new(&buf).to_vec();
    let snapshot = parse(&bytes, &file.name())?;
    Ok((
        format!("imported-{}", hex::encode(Sha256::digest(&bytes))),
        snapshot,
    ))
}
