//! Copies the saved loadout as a link or code and takes over a shared one after a preview.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use leptos::task::spawn_local;
use tb_domain::PatchData;
use wasm_bindgen_futures::JsFuture;

use crate::components::{PortraitSize, UnitPortrait};
use crate::tr;
use crate::viewmodel::{
    HangarLoadout, LoadoutCodeError, SharedLoadoutPreview, decode_loadout, encode_loadout,
    loadout_link, preview_shared_loadout,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Notice {
    LinkCopied,
    CodeCopied,
    Applied,
}

/// `shared` is the text in the paste field. The app fills it when a shared link is opened.
#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn LoadoutShare(
    loadout: RwSignal<HangarLoadout>,
    shared: RwSignal<String>,
) -> impl IntoView {
    let code = Memo::new(move |_| loadout.with(encode_loadout));
    let notice = RwSignal::new(None::<Notice>);
    // Text to copy by hand after the browser refused access to the clipboard.
    let manual_copy = RwSignal::new(None::<String>);
    let paste_field = NodeRef::<leptos::html::Input>::new();

    let copy = move |text: String, copied: Notice| {
        notice.set(None);
        manual_copy.set(None);
        spawn_local(async move {
            if write_clipboard(&text).await {
                notice.set(Some(copied));
            } else {
                manual_copy.set(Some(text));
            }
        });
    };
    let close_preview = move || {
        shared.set(String::new());
        // The button that had the focus is gone.
        if let Some(field) = paste_field.get_untracked() {
            let _ = field.focus();
        }
    };
    let preview = Memo::new(move |_| {
        shared.with(|text| {
            (!text.trim().is_empty()).then(|| {
                decode_loadout(text).map(|units| {
                    loadout
                        .with(|saved| preview_shared_loadout(&units, saved, PatchData::bundled()))
                })
            })
        })
    });

    view! {
        <section class="loadout-share" aria-labelledby="loadout-share-heading">
            <h2 id="loadout-share-heading" class="section-heading">{tr!("Share loadout")}</h2>
            <div class="loadout-share-row">
                <button
                    type="button"
                    class="btn-secondary"
                    disabled=move || code.with(Option::is_none)
                    on:click=move |_| if let Some(code) = code.get_untracked() {
                        copy(loadout_link(&code), Notice::LinkCopied);
                    }
                >{tr!("Copy link")}</button>
                <button
                    type="button"
                    class="btn-secondary"
                    disabled=move || code.with(Option::is_none)
                    on:click=move |_| if let Some(code) = code.get_untracked() {
                        copy(code, Notice::CodeCopied);
                    }
                >{tr!("Copy code")}</button>
                <input
                    type="text"
                    class="unit-search loadout-share-input"
                    placeholder=tr!("Paste a link or code…")
                    aria-label=tr!("Link or code of a shared loadout")
                    autocomplete="off"
                    spellcheck="false"
                    node_ref=paste_field
                    prop:value=move || shared.get()
                    on:input=move |ev| {
                        notice.set(None);
                        shared.set(event_target_value(&ev));
                    }
                />
            </div>
            {move || manual_copy.get().map(|text| view! { <ManualCopy text=text /> })}
            <p class="loadout-share-status" role="status">
                {move || match notice.get() {
                    Some(Notice::LinkCopied) => tr!("Link copied."),
                    Some(Notice::CodeCopied) => tr!("Code copied."),
                    Some(Notice::Applied) => tr!("Loadout saved."),
                    None if code.with(Option::is_none) => {
                        tr!("Equip techs on a unit to share your loadout.")
                    }
                    None => "",
                }}
            </p>
            {move || preview.get().map(|preview| match preview {
                Ok(preview) => view! {
                    <Preview
                        preview=preview
                        on_apply=Callback::new(move |result| {
                            loadout.set(result);
                            notice.set(Some(Notice::Applied));
                            close_preview();
                        })
                        on_discard=Callback::new(move |()| close_preview())
                    />
                }.into_any(),
                Err(error) => view! {
                    <p class="loadout-share-error" role="alert">{error_message(error)}</p>
                }.into_any(),
            })}
        </section>
    }
}

fn error_message(error: LoadoutCodeError) -> &'static str {
    match error {
        LoadoutCodeError::TooLong => tr!("This text is too long for a loadout code."),
        LoadoutCodeError::NotACode => tr!("No loadout code found. It starts with TBL1."),
        LoadoutCodeError::OtherVersion => {
            tr!("This code comes from another version of Tactibellum. Update the app to read it.")
        }
        LoadoutCodeError::Damaged => {
            tr!("This code is incomplete or has a typo. Copy it again.")
        }
    }
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; the item is private to this module"
)]
fn ManualCopy(text: String) -> impl IntoView {
    let field = NodeRef::<leptos::html::Input>::new();
    field.on_load(|field| {
        let _ = field.focus();
        field.select();
    });
    view! {
        <label class="loadout-share-manual">
            <span>{tr!("The clipboard is not available. Copy this text yourself:")}</span>
            <input type="text" class="unit-search" readonly=true node_ref=field value=text />
        </label>
    }
}

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; the item is private to this module"
)]
fn Preview(
    preview: SharedLoadoutPreview,
    on_apply: Callback<HangarLoadout>,
    on_discard: Callback<()>,
) -> impl IntoView {
    let SharedLoadoutPreview {
        changes,
        unchanged,
        unknown,
        over_slots,
        result,
    } = preview;
    let has_changes = !changes.is_empty();
    let summary = if has_changes {
        tr!(
            "Units that change: {}. Already the same: {}.",
            changes.len(),
            unchanged,
        )
    } else {
        tr!("This loadout changes nothing for you.").to_owned()
    };
    let techs = |label: &'static str, class: &'static str, names: Vec<String>| {
        (!names.is_empty()).then(|| {
            view! {
                <p class="tech-note">
                    <span class=class>{label}</span>
                    {names.join(", ")}
                </p>
            }
        })
    };
    view! {
        <div class="loadout-share-preview" role="group" aria-label=tr!("Preview")>
            <p role="status">{summary}</p>
            {(!unknown.is_empty()).then(|| view! {
                <p class="tech-note">
                    {tr!("Not in this version's catalog, left out: {}", unknown.join(", "))}
                </p>
            })}
            {(!over_slots.is_empty()).then(|| view! {
                <p class="tech-note">
                    {tr!("More techs than slots, left out: {}", over_slots.join(", "))}
                </p>
            })}
            {has_changes.then(|| view! {
                <ul class="loadout-share-changes">
                    {changes.into_iter().map(|change| view! {
                        <li>
                            <UnitPortrait id=change.unit_id size=PortraitSize::Library />
                            <div>
                                <strong>{change.unit}</strong>
                                {techs(tr!("Add"), "tech-note-label is-best", change.add)}
                                {techs(tr!("Remove"), "tech-note-label is-tradeoff", change.remove)}
                            </div>
                        </li>
                    }).collect_view()}
                </ul>
                <p class="tech-note">
                    {tr!("All other units keep their techs. This changes your loadout in Tactibellum, not in the game.")}
                </p>
            })}
            <div class="loadout-share-row">
                {has_changes.then(|| view! {
                    <button
                        type="button"
                        class="btn-primary"
                        on:click=move |_| on_apply.run(result.clone())
                    >{tr!("Apply to my loadout")}</button>
                })}
                <button
                    type="button"
                    class="btn-secondary"
                    on:click=move |_| on_discard.run(())
                >{tr!("Discard")}</button>
            </div>
        </div>
    }
}

/// Browsers offer the clipboard only on secure pages and may still refuse it.
async fn write_clipboard(text: &str) -> bool {
    let clipboard = window().navigator().clipboard();
    if clipboard.is_undefined() {
        return false;
    }
    JsFuture::from(clipboard.write_text(text)).await.is_ok()
}
