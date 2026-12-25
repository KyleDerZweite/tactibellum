//! Saves a board as a replay file that the player can open in the game.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_domain::RoundSnapshot;

use crate::i18n::translate;
use crate::tr;

/// A board after deployment, with the players on the south and north side.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportBoard {
    pub round: RoundSnapshot,
    pub blue: String,
    pub red: String,
    pub map_id: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct BoardExportRequest {
    pub board: ExportBoard,
    /// Save next to the game's own replays instead of in Downloads.
    pub to_game: bool,
    /// Receives the path of the new file.
    pub on_complete: Callback<Result<String, String>>,
}

/// Desktop access for exporting boards.
#[derive(Debug, Clone, Copy)]
pub struct BoardExportCallbacks {
    pub on_export: Callback<BoardExportRequest>,
    /// Whether the game's replay folder is known.
    pub has_game_folder: Signal<bool>,
}

#[derive(Debug, Clone, PartialEq)]
enum ExportState {
    Idle,
    Running,
    Done(String),
    Failed(String),
}

/// `board` is read on click. A change of `reset` clears the last result.
#[component]
pub(crate) fn BoardExport(
    callbacks: BoardExportCallbacks,
    board: Callback<(), Option<ExportBoard>>,
    #[prop(optional, into)] reset: Signal<usize>,
) -> impl IntoView {
    let state = RwSignal::new(ExportState::Idle);
    let run = RwSignal::new(0u32);
    Effect::new(move |_| {
        reset.track();
        run.update(|n| *n += 1);
        state.set(ExportState::Idle);
    });
    let save = move |to_game: bool| {
        if state.get_untracked() == ExportState::Running {
            return;
        }
        let Some(board) = board.run(()) else {
            state.set(ExportState::Failed(
                tr!("This round has no complete 1v1 board.").to_owned(),
            ));
            return;
        };
        run.update(|n| *n += 1);
        let current = run.get_untracked();
        state.set(ExportState::Running);
        callbacks.on_export.run(BoardExportRequest {
            board,
            to_game,
            on_complete: Callback::new(move |result: Result<String, String>| {
                if run.try_get_untracked() == Some(current) {
                    let _ = state.try_set(match result {
                        Ok(path) => ExportState::Done(path),
                        Err(reason) => ExportState::Failed(reason),
                    });
                }
            }),
        });
    };
    let busy = move || state.get() == ExportState::Running;
    view! {
        <details class="board-export">
            <summary>
                {tr!("Export for the game")}
                <span class="coach-flag">{tr!("Experimental")}</span>
            </summary>
            <p class="panel-muted small">
                {tr!("Saves this board as a new replay file. Open it in the game's replay list, go to the last round and take over the replay. We have not confirmed yet that the game accepts the file.")}
            </p>
            <div class="board-export-actions">
                <button type="button" class="live-control" disabled=busy on:click=move |_| save(false)>
                    {tr!("Save to Downloads")}
                </button>
                {move || callbacks.has_game_folder.get().then(|| view! {
                    <button type="button" class="live-control" disabled=busy on:click=move |_| save(true)>
                        {tr!("Save to the game's replay folder")}
                    </button>
                })}
            </div>
            <div role="status" aria-live="polite">
                {move || match state.get() {
                    ExportState::Idle => ().into_any(),
                    ExportState::Running => view! {
                        <p class="panel-muted small">{tr!("Saving…")}</p>
                    }.into_any(),
                    ExportState::Done(path) => view! {
                        <p class="small">{tr!("Saved:")}" "<span class="mono board-export-path">{path}</span></p>
                    }.into_any(),
                    ExportState::Failed(reason) => view! {
                        <p class="coach-error">{tr!("Export failed: {}", translate(&reason))}</p>
                    }.into_any(),
                }}
            </div>
        </details>
    }
}
