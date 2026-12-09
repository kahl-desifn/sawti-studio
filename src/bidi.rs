//! Right-to-left protection for subtitle lines.
//!
//! Premiere Pro, CapCut and VLC all lay subtitle text out with the Unicode bidi
//! algorithm, but none of them is told which direction a cue is *supposed* to
//! be. An Arabic line that also contains Latin letters or digits (very common in
//! Egyptian technical speech: `الـ CT scan بيبان`) can therefore be reordered
//! around the Latin run.
//!
//! The fix used here is the same one editors do by hand: prepend a Right-to-Left
//! Mark (`U+200F`) to Arabic-dominant lines that carry Latin text or digits, so
//! the paragraph direction is explicit before the first strong character.

use std::borrow::Cow;

/// Right-to-Left Mark.
pub const RLM: char = '\u{200F}';

/// True when `c` is an Arabic script letter (main block plus supplements and
/// presentation forms).
fn is_arabic_letter(c: char) -> bool {
    matches!(c as u32,
        0x0600..=0x06FF   // Arabic
        | 0x0750..=0x077F // Arabic Supplement
        | 0x08A0..=0x08FF // Arabic Extended-A
        | 0xFB50..=0xFDFF // Arabic Presentation Forms-A
        | 0xFE70..=0xFEFF // Arabic Presentation Forms-B
    )
}

fn is_latin_letter(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(c as u32,
            0x00C0..=0x024F // Latin-1 Supplement letters + Latin Extended-A/B
            | 0x1E00..=0x1EFF // Latin Extended Additional
        )
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit() || ('\u{0660}'..='\u{0669}').contains(&c)
}

/// Count of Arabic vs Latin letters in `text`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScriptCounts {
    pub arabic: usize,
    pub latin: usize,
}

impl ScriptCounts {
    /// Whether Arabic letters outnumber Latin ones (ties count as not dominant).
    pub fn arabic_dominant(&self) -> bool {
        self.arabic > 0 && self.arabic > self.latin
    }
}

/// Count Arabic and Latin letters in `text`.
pub fn script_counts(text: &str) -> ScriptCounts {
    let mut counts = ScriptCounts::default();
    for c in text.chars() {
        if is_arabic_letter(c) {
            counts.arabic += 1;
        } else if is_latin_letter(c) {
            counts.latin += 1;
        }
    }
    counts
}

/// Whether `text` is Arabic-dominant.
pub fn is_arabic_dominant(text: &str) -> bool {
    script_counts(text).arabic_dominant()
}

/// Whether `text` contains Latin letters or digits.
pub fn has_latin_or_digits(text: &str) -> bool {
    text.chars().any(|c| is_latin_letter(c) || is_digit(c))
}

/// Prepend [`RLM`] to Arabic-dominant lines that also carry Latin letters or
/// digits, so players keep the intended reading order.
///
/// Lines that are already marked, pure Arabic, or not Arabic-dominant are
/// returned unchanged (borrowed, no allocation).
pub fn protect_line(text: &str) -> Cow<'_, str> {
    if text.starts_with(RLM) {
        return Cow::Borrowed(text);
    }
    if is_arabic_dominant(text) && has_latin_or_digits(text) {
        let mut out = String::with_capacity(text.len() + RLM.len_utf8());
        out.push(RLM);
        out.push_str(text);
        return Cow::Owned(out);
    }
    Cow::Borrowed(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_arabic_and_latin_letters() {
        let counts = script_counts("الـ CT scan بيبان");
        assert_eq!(counts.arabic, 8);
        assert_eq!(counts.latin, 6);
        assert!(counts.arabic_dominant());
    }

    #[test]
    fn mixed_arabic_line_gets_rlm_prefix() {
        let protected = protect_line("الـ CT scan بيبان");
        assert!(protected.starts_with(RLM));
        assert!(protected.contains("CT scan"));
    }

    #[test]
    fn pure_arabic_line_is_untouched() {
        let line = "المحاضرة النهاردة عن القلب";
        assert!(matches!(protect_line(line), Cow::Borrowed(_)));
        assert_eq!(protect_line(line), line);
    }

    #[test]
    fn pure_english_line_is_untouched() {
        let line = "the mitral valve opens in diastole";
        assert_eq!(protect_line(line), line);
    }

    #[test]
    fn latin_dominant_line_is_untouched() {
        let line = "the CT scan shows الـ lesion";
        assert!(!is_arabic_dominant(line));
        assert_eq!(protect_line(line), line);
    }

    #[test]
    fn arabic_with_digits_gets_marked() {
        let line = "الضغط 120 على 80";
        assert!(protect_line(line).starts_with(RLM));
    }

    #[test]
    fn already_marked_line_is_not_double_marked() {
        let marked = format!("{RLM}الـ CT scan بيبان");
        assert_eq!(protect_line(&marked), marked);
    }
}
