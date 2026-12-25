//! User-facing error messages without private paths.

use tb_domain::msg;
use tb_ui::i18n::translate;
use tb_ui::tr;

use crate::desktop::LIBRARY_TIMEOUT_MESSAGE;

pub(crate) const STORAGE_ERROR: &str =
    msg!("Browser replay storage unavailable. Imported replays still work in this session.");

/// Message for display in the current language. Classifies the raw English error, so call it
/// when a view renders and keep the raw error in signals.
pub(crate) fn sanitize_error(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if raw == STORAGE_ERROR
        || matches!(
            raw,
            "The sharing status could not be updated."
                | "Local storage worker failed. Please try again."
        )
    {
        return translate(raw).to_owned();
    }
    if lower.contains("database") || lower.contains("sqlite") {
        return if lower.contains("locked") || lower.contains("busy") {
            tr!("The local database is busy. Wait a moment and try Rescan.")
        } else if lower.contains("disk is full") {
            tr!("Free up disk space for the local database and try Rescan.")
        } else {
            tr!("Could not access the local database. Check file permissions and try Rescan.")
        }
        .to_owned();
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        translate(LIBRARY_TIMEOUT_MESSAGE).to_owned()
    } else if lower.contains("permission denied") || lower.contains("access is denied") {
        tr!("Permission denied while accessing the replay folder. Check folder permissions or Settings.")
            .to_owned()
    } else if lower.contains("too large") || lower.contains("exceeds") {
        tr!("Replay file exceeds the supported size limit.").to_owned()
    } else if lower.contains(".grbr") || lower.contains("parse") || lower.contains("xml") {
        tr!("Could not read this replay. Make sure it is a valid Mechabellum replay.").to_owned()
    } else if lower.contains("discover") || lower.contains("install") || lower.contains("steam") {
        tr!("Could not locate the Mechabellum install folder. Check Settings and try Rescan.")
            .to_owned()
    } else if lower.contains("list_replays")
        || lower.contains("read_dir")
        || lower.contains("scan")
        || lower.contains("directory")
    {
        tr!("Could not scan the local replay folder. Check Settings and try Rescan.").to_owned()
    } else if lower.contains("not found") || lower.contains("no such file") {
        tr!("The selected replay is no longer available on disk.").to_owned()
    } else {
        tr!("An unexpected error occurred while loading replay data.").to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_error_hides_private_paths_and_classifies_library_failures() {
        let cases = [
            (
                "Local database is temporarily locked: /home/alice/db",
                "database is busy",
            ),
            (
                "discover_installs failed for /home/alice/.steam/steam/steamapps",
                "install folder",
            ),
            (
                "list_replays: read_dir C:\\Users\\alice\\AppData\\LocalLow\\Replays failed",
                "scan the local replay folder",
            ),
            (
                "Permission denied: /home/alice/Mechabellum/Replays",
                "Permission denied",
            ),
            ("Timed out while scanning /home/alice/replays", "Timed out"),
            (
                "failed to parse /home/alice/match.grbr: invalid xml",
                "valid Mechabellum replay",
            ),
        ];

        for (raw, expected_fragment) in cases {
            let sanitized = sanitize_error(raw);
            assert!(
                sanitized.contains(expected_fragment),
                "expected `{expected_fragment}` in `{sanitized}`"
            );
            assert!(
                !sanitized.contains("alice")
                    && !sanitized.contains("/home/")
                    && !sanitized.contains("C:\\Users\\"),
                "private path leaked in `{sanitized}`"
            );
        }
    }
}
