//! Browser build. Replays are read with the shared core in WebAssembly and never leave the page.
//! Inside the Tauri desktop shell the same page also lists and watches local game replays.

mod desktop;
mod tauri_bridge;

use leptos::prelude::*;
use leptos::task::spawn_local;
use tb_domain::{MatchSnapshot, PatchData};
use tb_grbr::{MAX_REPLAY_BYTES, ReplayError};
use tb_ui::ReplayWorkspace;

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

#[derive(Debug, Clone, Copy)]
struct ReplayLoad {
    result: RwSignal<Option<(Option<String>, Loaded)>>,
    request: RwSignal<u64>,
}

impl ReplayLoad {
    fn begin(self) -> u64 {
        self.request.update(|request| *request += 1);
        self.request.get_untracked()
    }

    fn finish(self, request: u64, path: Option<String>, result: Loaded) {
        if self.request.get_untracked() == request {
            self.result.set(Some((path, result)));
        }
    }

    fn sample(self) {
        self.finish(self.begin(), None, parse(SAMPLE, SAMPLE_NAME));
    }
}

#[component]
fn ReplayFileInput(
    load: ReplayLoad,
    #[prop(optional)] node_ref: NodeRef<leptos::html::Input>,
    #[prop(optional)] hidden: bool,
) -> impl IntoView {
    let on_file = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        input.set_value("");
        let request = load.begin();
        if file.size() > MAX_REPLAY_BYTES as f64 {
            load.finish(request, None, Err(ReplayError::TooLarge.to_string()));
            return;
        }
        spawn_local(async move {
            let result = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
                Ok(buffer) => parse(&js_sys::Uint8Array::new(&buffer).to_vec(), &file.name()),
                Err(_) => Err("The file could not be read.".to_owned()),
            };
            load.finish(request, None, result);
        });
    };
    view! { <input type="file" accept=".grbr,.xml" hidden=hidden node_ref=node_ref on:change=on_file /> }
}

fn replay_content(result: Loaded) -> AnyView {
    match result {
        Ok(snapshot) => view! { <ReplayWorkspace snapshot /> }.into_any(),
        Err(message) => view! { <p role="alert" class="error">{message}</p> }.into_any(),
    }
}

#[component]
fn App() -> impl IntoView {
    let load = ReplayLoad {
        result: RwSignal::new(None),
        request: RwSignal::new(0),
    };

    if tauri_bridge::is_tauri() {
        return view! { <desktop::DesktopShell load /> }.into_any();
    }

    view! {
        <main>
            <header class="hero">
                <div class="hero-copy">
                    <p class="brand">"Tactibellum"</p>
                    <h1>"Replay analyzer"</h1>
                    <p>"Open a Mechabellum replay to inspect each round. The file stays in your browser."</p>
                    <div class="controls">
                        <label class="file-control">
                            "Replay file"
                            <ReplayFileInput load />
                        </label>
                        <button type="button" on:click=move |_| load.sample()>
                            "Load sample replay"
                        </button>
                    </div>
                </div>
            </header>
            {move || load.result.get().map(|(_, result)| replay_content(result))}
        </main>
    }.into_any()
}
