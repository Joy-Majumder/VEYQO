//! Terminal styling: capability detection, a small color palette, symbols,
//! and display-width text helpers.
//!
//! The palette has four colors: cyan accent, green success, yellow warning,
//! and red error. Muted text uses the DIM attribute so it works on dark and
//! light themes. Symbols always come with words, so color is never the only
//! signal. When stdout is not a terminal (pipes, CI), ANSI output is disabled.

use std::io::IsTerminal;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Semantic text tone used by styled output and the TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Default foreground.
    Base,
    /// Bold emphasis for titles and values.
    Bold,
    /// Secondary text, labels, timestamps.
    Muted,
    /// Focus, keys, primary actions.
    Accent,
    /// Successful or completed state.
    Success,
    /// Waiting or degraded state.
    Warning,
    /// Failed or destructive state.
    Error,
}

/// Terminal capability and palette settings for one CLI call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    ansi: bool,
    color: bool,
    unicode: bool,
}

impl Theme {
    /// Detect terminal capabilities from stdout and the environment.
    ///
    /// `no_color` comes from the `--no-color` flag. `NO_COLOR` and `TERM=dumb`
    /// also disable color. ANSI codes are used only on an interactive stdout.
    pub fn detect(no_color: bool) -> Self {
        let dumb = std::env::var("TERM")
            .map(|term| term.eq_ignore_ascii_case("dumb"))
            .unwrap_or(false);
        let tty = std::io::stdout().is_terminal();
        let no_color_env = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        let ansi = tty && !dumb;
        Self {
            ansi,
            color: ansi && !no_color && !no_color_env,
            unicode: !dumb,
        }
    }

    /// Plain theme with no ANSI output. Used in tests.
    #[cfg(test)]
    pub fn plain() -> Self {
        Self {
            ansi: false,
            color: false,
            unicode: true,
        }
    }

    /// True when colors are enabled.
    pub fn color_enabled(&self) -> bool {
        self.color
    }

    /// True when ANSI escape codes may be written.
    pub fn ansi_enabled(&self) -> bool {
        self.ansi
    }

    /// True when Unicode symbols can be used.
    pub fn unicode_enabled(&self) -> bool {
        self.unicode
    }

    /// Apply an SGR code to text. Returns plain text when ANSI is off.
    pub fn paint(&self, code: &str, text: &str) -> String {
        if self.ansi && !code.is_empty() {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    /// Style text for a semantic tone.
    pub fn tone(&self, tone: Tone, text: &str) -> String {
        if !self.ansi {
            return text.to_owned();
        }
        let code = match tone {
            Tone::Base => return text.to_owned(),
            Tone::Muted => "2",
            Tone::Bold => "1",
            Tone::Accent if self.color => "36",
            Tone::Success if self.color => "32",
            Tone::Warning if self.color => "33",
            Tone::Error if self.color => "31",
            Tone::Accent | Tone::Success | Tone::Warning | Tone::Error => "1",
        };
        format!("\x1b[{code}m{text}\x1b[0m")
    }
}

/// Pair a status with a symbol and a tone. The word is always present.
pub fn badge(theme: &Theme, tone: Tone, symbol: &str, text: &str) -> String {
    let plain = if symbol.is_empty() {
        text.to_owned()
    } else {
        format!("{symbol} {text}")
    };
    theme.tone(tone, &plain)
}

/// Screen width used for non-TUI output.
pub fn output_width(theme: &Theme) -> usize {
    if theme.ansi_enabled() {
        crossterm::terminal::size()
            .ok()
            .map(|(width, _)| width as usize)
            .unwrap_or(100)
            .clamp(60, 120)
    } else {
        120
    }
}

/// Display width of plain text.
pub fn text_width(text: &str) -> usize {
    text.width()
}

/// Truncate plain text to a display width, on grapheme boundaries, with `…`.
pub fn truncate(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if text_width(text) <= max_width {
        return text.to_owned();
    }
    let budget = max_width.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0usize;
    for grapheme in text.graphemes(true) {
        let width = grapheme.width();
        if used + width > budget {
            break;
        }
        out.push_str(grapheme);
        used += width;
    }
    out.push('…');
    out
}

/// Pad plain text with spaces to a display width.
pub fn pad(text: &str, width: usize) -> String {
    let current = text_width(text);
    if current >= width {
        text.to_owned()
    } else {
        format!("{text}{}", " ".repeat(width - current))
    }
}

/// Wrap plain text to lines no wider than `max_width` display cells.
///
/// Words longer than the width are split on grapheme boundaries. Existing
/// newlines start new lines; empty lines are kept.
pub fn wrap(text: &str, max_width: usize) -> Vec<String> {
    if max_width == 0 {
        return text.lines().map(str::to_owned).collect();
    }
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut current_width = 0usize;
        for word in paragraph.split(' ').filter(|word| !word.is_empty()) {
            let mut remaining = word;
            while !remaining.is_empty() {
                let word_width = remaining.width();
                if current.is_empty() && word_width > max_width {
                    let mut chunk = String::new();
                    let mut chunk_width = 0usize;
                    let mut consumed = 0usize;
                    for (index, grapheme) in remaining.grapheme_indices(true) {
                        let width = grapheme.width();
                        if chunk_width + width > max_width && !chunk.is_empty() {
                            break;
                        }
                        chunk.push_str(grapheme);
                        chunk_width += width;
                        consumed = index + grapheme.len();
                    }
                    lines.push(chunk);
                    remaining = &remaining[consumed..];
                    continue;
                }
                let needed = if current.is_empty() {
                    word_width
                } else {
                    current_width + 1 + word_width
                };
                if !current.is_empty() && needed > max_width {
                    lines.push(std::mem::take(&mut current));
                    current_width = 0;
                    continue;
                }
                if !current.is_empty() {
                    current.push(' ');
                    current_width += 1;
                }
                current.push_str(remaining);
                current_width += word_width;
                remaining = "";
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_theme_never_emits_ansi() {
        let theme = Theme::plain();
        assert!(!theme.ansi_enabled());
        assert!(!theme.color_enabled());
        assert_eq!(theme.tone(Tone::Success, "ok"), "ok");
        assert_eq!(theme.tone(Tone::Error, "bad"), "bad");
    }

    #[test]
    fn truncate_and_pad_use_display_width() {
        assert_eq!(text_width("abc"), 3);
        assert_eq!(text_width("你好"), 4);
        assert_eq!(truncate("hello world", 5), "hell…");
        assert_eq!(truncate("hello", 5), "hello");
        assert_eq!(truncate("你好世界", 5), "你好…");
        assert_eq!(pad("你好", 6), "你好  ");
        assert_eq!(pad("abcdef", 3), "abcdef");
    }

    #[test]
    fn wrap_keeps_lines_within_width() {
        let lines = wrap("alpha beta gamma delta", 11);
        assert_eq!(lines, vec!["alpha beta", "gamma delta"]);
        for line in &lines {
            assert!(text_width(line) <= 11);
        }

        let long = wrap("supercalifragilistic", 6);
        assert!(long.iter().all(|line| text_width(line) <= 6));
        assert_eq!(long.concat(), "supercalifragilistic");

        assert_eq!(wrap("a\n\nb", 10), vec!["a", "", "b"]);
    }

    #[test]
    fn badge_always_contains_the_word() {
        let plain = badge(&Theme::plain(), Tone::Success, "✓", "completed");
        assert_eq!(plain, "✓ completed");
    }
}
