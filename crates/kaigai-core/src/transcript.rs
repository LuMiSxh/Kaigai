//! Session subtitle transcript log with `SubRip` (`.srt`) and plain-text export.

use std::fmt::Write as _;

/// One finalized subtitle utterance recorded during a live session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptEntry {
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Ordered log of finalized captions for the active or most recent session.
#[derive(Debug, Default, Clone)]
pub struct TranscriptLog {
    entries: Vec<TranscriptEntry>,
}

impl TranscriptLog {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn push(&mut self, start_ms: u64, end_ms: u64, text: impl Into<String>) {
        let text = text.into();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let at = self
            .entries
            .partition_point(|entry| entry.start_ms <= start_ms);
        self.entries.insert(
            at,
            TranscriptEntry {
                index: 0,
                start_ms,
                end_ms: end_ms.max(start_ms.saturating_add(1)),
                text: trimmed.to_owned(),
            },
        );
        self.renumber();
    }

    /// Drops the entries starting at or after `start_ms`.
    pub fn truncate_from(&mut self, start_ms: u64) {
        self.entries.truncate(
            self.entries
                .partition_point(|entry| entry.start_ms < start_ms),
        );
    }

    fn renumber(&mut self) {
        for (position, entry) in self.entries.iter_mut().enumerate() {
            entry.index = position + 1;
        }
    }

    #[must_use]
    pub fn entries(&self) -> &[TranscriptEntry] {
        &self.entries
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn last_text(&self) -> Option<&str> {
        self.entries.last().map(|entry| entry.text.as_str())
    }
}

/// Format transcript entries as a standard `SubRip` (`.srt`) document.
#[must_use]
pub fn format_srt(entries: &[TranscriptEntry]) -> String {
    let mut out = String::new();
    for (idx, entry) in entries.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let end_ms = entry.end_ms.max(entry.start_ms.saturating_add(1));
        let _ = writeln!(out, "{}", idx + 1);
        let _ = writeln!(
            out,
            "{} --> {}",
            format_srt_timestamp(entry.start_ms),
            format_srt_timestamp(end_ms),
        );
        let _ = writeln!(out, "{}", entry.text.trim());
    }
    out
}

/// Format transcript entries as plain lines separated by newlines.
#[must_use]
pub fn format_txt(entries: &[TranscriptEntry]) -> String {
    let mut out = String::new();
    for entry in entries {
        let _ = writeln!(out, "{}", entry.text.trim());
    }
    out
}

fn format_srt_timestamp(total_ms: u64) -> String {
    let millis = total_ms % 1_000;
    let total_secs = total_ms / 1_000;
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;
    format!("{hours:02}:{mins:02}:{secs:02},{millis:03}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_stay_ordered_by_start_and_numbered() {
        let mut log = TranscriptLog::new();
        log.push(5_000, 6_000, "late");
        log.push(1_000, 2_000, "early");
        log.push(5_000, 6_500, "tie");
        let seen: Vec<_> = log
            .entries()
            .iter()
            .map(|entry| (entry.index, entry.start_ms, entry.text.as_str()))
            .collect();
        assert_eq!(
            seen,
            [(1, 1_000, "early"), (2, 5_000, "late"), (3, 5_000, "tie")]
        );
    }

    #[test]
    fn truncate_from_drops_entries_starting_at_or_after() {
        let mut log = TranscriptLog::new();
        log.push(1_000, 2_000, "a");
        log.push(5_000, 6_000, "b");
        log.push(9_000, 9_500, "c");
        log.truncate_from(5_000);
        assert_eq!(log.entries().len(), 1);
        assert_eq!(log.last_text(), Some("a"));
    }

    #[test]
    fn formats_srt_with_zero_padded_timestamps_and_clamped_end() {
        let mut log = TranscriptLog::new();
        log.push(1_250, 4_500, "Hello everyone!");
        log.push(3_661_005, 3_661_005, "  Thanks for watching the stream. ");

        let expected = "\
1
00:00:01,250 --> 00:00:04,500
Hello everyone!

2
01:01:01,005 --> 01:01:01,006
Thanks for watching the stream.
";
        assert_eq!(format_srt(log.entries()), expected);
    }

    #[test]
    fn formats_plain_text_and_ignores_blank_entries() {
        let mut log = TranscriptLog::new();
        log.push(0, 500, "   ");
        log.push(500, 1_500, "First line");
        log.push(1_500, 3_000, "Second line");

        assert_eq!(log.entries().len(), 2);
        assert_eq!(log.last_text(), Some("Second line"));
        assert_eq!(format_txt(log.entries()), "First line\nSecond line\n");
    }
}
