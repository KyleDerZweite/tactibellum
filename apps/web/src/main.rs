//! Browser build. Replays are read with the shared core in WebAssembly and never leave the page.
//! Inside the Tauri desktop shell the same page also lists and watches local game replays.

mod desktop;
mod tauri_bridge;

use leptos::prelude::*;
use leptos::task::spawn_local;
use tb_domain::{MatchSnapshot, PatchData};
use tb_grbr::{MAX_REPLAY_BYTES, ReplayError};
use tb_ui::MatchSummary;

const SAMPLE_NAME: &str = "ranked-2379.grbr";
const SAMPLE: &[u8] = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");

pub(crate) type Loaded = Result<MatchSnapshot, String>;

fn parse(bytes: &[u8], name: &str) -> Loaded {
    tb_grbr::parse_replay(bytes, name, Some(PatchData::bundled())).map_err(|e| e.to_string())
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let (loaded, set_loaded) = signal(None::<Loaded>);
    let on_file = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        if file.size() > MAX_REPLAY_BYTES as f64 {
            set_loaded.set(Some(Err(ReplayError::TooLarge.to_string())));
            return;
        }
        spawn_local(async move {
            let result = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                Ok(buffer) => parse(&js_sys::Uint8Array::new(&buffer).to_vec(), &file.name()),
                Err(_) => Err("The file could not be read.".to_owned()),
            };
            set_loaded.set(Some(result));
        });
    };

    view! {
        <main>
            <header class="hero">
                <div class="hero-copy">
                    <p class="brand">"Tactibellum"</p>
                    <h1>"Replay analyzer"</h1>
                    {if tauri_bridge::is_tauri() {
                        view! {
                            <p>"Open a Mechabellum replay to inspect each round. Replays stay on this device."</p>
                        }
                            .into_any()
                    } else {
                        view! {
                            <p>"Open a Mechabellum replay to inspect each round. The file stays in your browser."</p>
                        }
                            .into_any()
                    }}
                    <div class="controls">
                        <label class="file-control">
                            "Replay file"
                            <input type="file" accept=".grbr,.xml" on:change=on_file />
                        </label>
                        <button type="button" on:click=move |_| set_loaded.set(Some(parse(SAMPLE, SAMPLE_NAME)))>
                            "Load sample replay"
                        </button>
                    </div>
                    {tauri_bridge::is_tauri().then(|| view! { <desktop::DesktopIngest set_loaded /> })}
                </div>
            </header>
            {move || {
                loaded
                    .get()
                    .map(|result| match result {
                        Ok(snapshot) => view! { <MatchSummary snapshot /> }.into_any(),
                        Err(message) => view! { <p role="alert" class="error">{message}</p> }.into_any(),
                    })
            }}
        </main>
    }
}
