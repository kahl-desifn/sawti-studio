//! Plain-text encoder.
//!
//! One cue per line, no timestamps. Useful for feeding a transcript into a
//! language model or a document without parsing subtitle syntax.

use std::io::Write;

use crate::Result;
use crate::bidi;
use crate::segment_encoder::SegmentEncoder;
use crate::segments::Segment;

/// A `SegmentEncoder` that writes one line of text per segment.
pub struct TxtEncoder<W: Write> {
    w: W,
    fix_bidi: bool,
    closed: bool,
}

impl<W: Write> TxtEncoder<W> {
    /// Create a plain-text encoder.
    pub fn new(w: W, fix_bidi: bool) -> Self {
        Self {
            w,
            fix_bidi,
            closed: false,
        }
    }
}

impl<W: Write> SegmentEncoder for TxtEncoder<W> {
    fn write_segment(&mut self, seg: &Segment) -> Result<()> {
        if self.closed {
            return Err(crate::Error::invalid_input(
                "cannot write segment: encoder is already closed",
            ));
        }

        let text = if self.fix_bidi {
            bidi::protect_line(&seg.text)
        } else {
            std::borrow::Cow::Borrowed(seg.text.as_str())
        };
        writeln!(&mut self.w, "{}", text.trim())?;
        self.w.flush()?;
        Ok(())
    }

    fn close(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        self.w.flush()?;
        self.closed = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(text: &str) -> Segment {
        Segment {
            start_seconds: 0.0,
            end_seconds: 1.0,
            text: text.to_owned(),
            tokens: Vec::new(),
            language_code: "en".to_owned(),
            next_speaker_turn: false,
        }
    }

    #[test]
    fn writes_one_line_per_segment() -> anyhow::Result<()> {
        let mut out = Vec::new();
        let mut enc = TxtEncoder::new(&mut out, false);
        enc.write_segment(&seg(" hello "))?;
        enc.write_segment(&seg("world"))?;
        enc.close()?;
        assert_eq!(String::from_utf8(out)?, "hello\nworld\n");
        Ok(())
    }

    #[test]
    fn empty_run_writes_nothing() -> anyhow::Result<()> {
        let mut out = Vec::new();
        let mut enc = TxtEncoder::new(&mut out, true);
        enc.close()?;
        assert_eq!(String::from_utf8(out)?, "");
        Ok(())
    }
}
