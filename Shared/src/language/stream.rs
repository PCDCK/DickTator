use super::{LanguageModel, Result};
use crate::{LANGUAGES, Models, studio::MODEL};
use std::sync::Arc;
use tinyasr::VadState;

// Silero consumes 32 ms frames at 16 kHz. All decisions are on this clock,
// so a file read, a Windows capture block and a Swift tap behave identically.
const FRAME: usize = 512;
const PAD: usize = 7 * FRAME;
const PAUSE: usize = 10 * FRAME;
const TURN_PAUSE: usize = 8 * FRAME;
const STABLE_SPEECH: usize = 40 * FRAME;
const RESET_VAD: usize = 5 * FRAME;
const FIRST_PAUSE: usize = 24 * FRAME;
const SILENT_LEAD: usize = 4 * crate::SAMPLE_RATE as usize;
const MIN_EVIDENCE: usize = 6 * FRAME;
const WINDOW: usize = 38 * FRAME;
const STEP: usize = 10 * FRAME;
const MAX_ONSET: usize = 88;
const ONSET_PROBES: [usize; 5] = [26, 32, 46, 62, MAX_ONSET];

/// Consecutive original samples of one track. The first position is zero.
/// Finish the old decoder only on a language change or at end of stream.
pub struct SpeechChunk<'a> {
    pub language: &'static str,
    pub start_sample: u64,
    pub pcm: &'a [f32],
}

type Emit<'a> = dyn FnMut(SpeechChunk<'_>) -> Result<()> + 'a;

#[derive(Clone, Copy)]
enum Phase {
    Quiet,
    Onset(usize),
    Speech,
    Ended,
}

/// TinyLID keeps some probability outside the two allowed languages. A
/// lopsided ratio of two very small numbers is weak evidence on short clips.
struct Score {
    language: &'static str,
    probability: f32,
    share: f32,
}

impl Score {
    fn strong(&self, probability: f32, share: f32) -> bool {
        self.probability >= probability && self.share >= share
    }

    // Calibrated on FLEURS dev, with the same bounds in both directions.
    // Very short excerpts bias the forced choice toward Russian.
    fn enough(&self, frames: usize) -> bool {
        match frames {
            0..=26 => self.strong(0.85, 0.999),
            27..=32 => self.strong(0.42, 0.99),
            33..=46 => self.strong(0.35, 0.985),
            47..=62 => self.strong(0.20, 0.95),
            _ => self.strong(0.05, 0.75),
        }
    }

    // The first short window can still favor the previous language. Wait
    // for the next probe before relaxing its confidence threshold. A switch
    // needs either the normal score or two consecutive supporting votes.
    fn accept_onset(&self, frames: usize, active: Option<&str>, changing: bool) -> bool {
        self.enough(frames)
            || match active {
                Some(lang) if lang == self.language => {
                    frames >= ONSET_PROBES[1] && self.strong(0.20, 0.95)
                }
                Some(_) if changing => {
                    self.strong(0.35, 0.95)
                        || (frames >= ONSET_PROBES[2] && self.strong(0.20, 0.985))
                }
                _ => false,
            }
    }
}

/// One detector per independent stream. Only the read-only models and the ASR
/// worker pool are shared. PCM waits here for a bounded time *before* decoding,
/// so assessing a switch never transcribes the same audio twice.
pub struct StreamingDetector<'a> {
    models: &'a Models,
    lid: Arc<LanguageModel>,
    indices: [usize; 2],
    fallback: &'static str,
    active: Option<&'static str>,
    vad: VadState,
    phase: Phase,
    quiet: usize,
    silent: usize,
    changing: bool,
    pending: Vec<f32>,
    start_sample: u64,
}

impl<'a> StreamingDetector<'a> {
    pub fn new(models: &'a Models, lid: Arc<LanguageModel>, fallback: &str) -> Result<Self> {
        let fallback = LANGUAGES
            .into_iter()
            .find(|&s| s == fallback)
            .ok_or(MODEL)?;
        let names = models.langs();
        let mut indices = [0; 2];
        for (index, code) in indices.iter_mut().zip(LANGUAGES) {
            if !names.contains(&code) {
                return Err(MODEL);
            }
            *index = lid
                .languages()
                .iter()
                .position(|x| x == code)
                .ok_or(MODEL)?;
        }
        Ok(Self {
            models,
            lid,
            indices,
            fallback,
            active: None,
            vad: VadState::new(),
            phase: Phase::Quiet,
            quiet: 0,
            silent: 0,
            changing: false,
            pending: Vec::new(),
            start_sample: 0,
        })
    }

    /// No language is reported for initial silence, even when very long
    /// silence is forwarded using the configured fallback to bound memory.
    pub fn active_language(&self) -> Option<&'static str> {
        self.active
    }

    /// Consume 16 kHz mono PCM in arbitrary block sizes. A callback error
    /// cancels the stream and is returned unchanged to the worker.
    pub fn push(
        &mut self,
        mut pcm: &[f32],
        mut emit: impl FnMut(SpeechChunk<'_>) -> Result<()>,
    ) -> Result<()> {
        if matches!(self.phase, Phase::Ended) {
            return Err("Обработка отменена");
        }
        while !pcm.is_empty() {
            let n = (FRAME - self.pending.len() % FRAME).min(pcm.len());
            self.pending.extend_from_slice(&pcm[..n]);
            pcm = &pcm[n..];
            if self.pending.len().is_multiple_of(FRAME) {
                self.advance(&mut emit)?;
            }
        }
        Ok(())
    }

    /// Drain the short tail, including the last incomplete Silero frame.
    pub fn finish(&mut self, mut emit: impl FnMut(SpeechChunk<'_>) -> Result<()>) -> Result<()> {
        if !matches!(self.phase, Phase::Ended) {
            self.resolve(0, &mut emit)?;
            self.phase = Phase::Ended;
        }
        Ok(())
    }

    fn hear_frame(&mut self) -> bool {
        let frame = &self.pending[self.pending.len() - FRAME..];
        let p = self.models.voice_activity().chunk(&mut self.vad, frame);
        // Two frames below -80 dBFS can mark even a very short digital gap.
        // Silence can update the VAD, but is never evidence for a language.
        let silent = frame.iter().all(|x| x.abs() < 0.0001);
        self.silent = if silent {
            (self.silent + FRAME).min(FIRST_PAUSE)
        } else {
            0
        };
        let voice = !silent && (p > 0.5 || (!matches!(self.phase, Phase::Quiet) && p > 0.35));
        self.quiet = if voice {
            0
        } else {
            (self.quiet + FRAME).min(FIRST_PAUSE)
        };
        // Do not let a loud speaker's recurrent state mask the next, quieter one.
        if self.quiet == RESET_VAD && !matches!(self.phase, Phase::Quiet) {
            self.vad = VadState::new();
        }
        voice
    }

    // Short gaps also occur inside phrases. Flush one early only when the
    // buffered words still support the current language. Otherwise keep the
    // first syllables of a potentially new speaker until the next probe.
    fn digital_boundary(&self) -> bool {
        if self.silent != 2 * FRAME || self.active.is_none() {
            return false;
        }
        let end = self.pending.len().saturating_sub(self.quiet);
        let start = match self.phase {
            Phase::Speech => end.saturating_sub(WINDOW),
            Phase::Onset(start) => start,
            _ => return false,
        };
        if end < start + MIN_EVIDENCE {
            return matches!(self.phase, Phase::Speech);
        }
        let score = self.score(&self.pending[start..end]);
        // Exact zeros can come from a muted digital source. A quiet
        // consonant or a pause inside a phrase needs stronger evidence.
        let clean = self.pending[self.pending.len().saturating_sub(2 * FRAME)..]
            .iter()
            .all(|&s| s == 0.);
        score.language == self.current()
            && (score.strong(0.20, 0.95) || (clean && score.strong(0.03, 0.75)))
    }

    // After a confirmed language, a 256 ms pause can already mark a turn.
    // Keep hesitant first words until there is enough evidence to score them.
    fn turn_pause(&self) -> bool {
        if self.active.is_none() || self.quiet < TURN_PAUSE {
            return false;
        }
        let n = self.pending.len();
        let ready = match self.phase {
            Phase::Speech => true,
            Phase::Onset(start) => {
                let evidence = if self.changing {
                    STABLE_SPEECH
                } else {
                    ONSET_PROBES[0] * FRAME
                };
                n >= start + self.quiet + evidence
            }
            _ => false,
        };
        // A syllable can resume before the VAD turns on. Only shorten
        // the pause if the last frame is still below -50 dBFS.
        ready && self.pending[n - FRAME..].iter().map(|x| x * x).sum::<f32>() < FRAME as f32 * 1e-5
    }

    fn advance(&mut self, emit: &mut Emit<'_>) -> Result<()> {
        let n = self.pending.len();
        let voice = self.hear_frame();
        let pause = self.quiet >= FIRST_PAUSE
            || (matches!(self.phase, Phase::Speech) && self.quiet >= PAUSE)
            || self.turn_pause();
        let early = !pause && self.digital_boundary();
        match self.phase {
            Phase::Quiet if voice => self.phase = Phase::Onset(n.saturating_sub(PAD)),
            Phase::Quiet => {
                // Avoid creating a throwaway decoder for leading silence.
                // Once started, stream silence in the same steps as speech.
                let lead = if self.start_sample == 0 {
                    SILENT_LEAD
                } else {
                    STEP
                };
                if n >= PAD + lead {
                    self.send(n - PAD, self.current(), emit)?;
                }
            }
            _ if pause || early => {
                let keep = (self.quiet / (2 * FRAME) * FRAME).min(PAD);
                if early {
                    // digital_boundary already checked this window.
                    self.send(n.saturating_sub(keep), self.current(), emit)?;
                } else {
                    self.resolve(keep, emit)?;
                }
                self.phase = Phase::Quiet;
                self.changing = false;
                if self.quiet < RESET_VAD {
                    self.vad = VadState::new();
                }
            }
            Phase::Onset(start) => {
                let frames = (n - start) / FRAME;
                if ONSET_PROBES.contains(&frames) {
                    let score = self.score(&self.pending[start..]);
                    if score.accept_onset(frames, self.active, self.changing) {
                        self.active = Some(score.language);
                    } else if frames < MAX_ONSET {
                        self.changing = self.active.is_some_and(|lang| score.language != lang)
                            && score.strong(0.20, 0.80);
                        return Ok(());
                    }
                    self.changing = false;
                    self.send(n, self.current(), emit)?;
                    self.phase = Phase::Speech;
                }
            }
            Phase::Speech => self.monitor(emit)?,
            Phase::Ended => unreachable!(),
        }
        Ok(())
    }

    // Without a pause, recheck every 320 ms. Keep the uncertain tail until a
    // second observation or a strong vote, then confirm on a shifted window.
    fn monitor(&mut self, emit: &mut Emit<'_>) -> Result<()> {
        let n = self.pending.len();
        if n < WINDOW || !(n - WINDOW).is_multiple_of(STEP) {
            return Ok(());
        }
        let start = level_change(&self.pending, n - 18 * FRAME).unwrap_or(9 * FRAME);
        let score = self.score(&self.pending[start..]);
        let changed = score.language != self.current();
        if self.active.is_none() && !changed && score.strong(0.35, 0.985) {
            self.active = Some(score.language);
        }
        let repeated = self.changing;
        self.changing = changed && score.strong(0.08, 0.88);
        if !changed && score.strong(0.10, 0.85) {
            // A gap shorter than a VAD frame can still separate two
            // sources. Preserve one more step if the longer probe was
            // ambiguous across such a gap. The bound below still applies.
            let uncertain = n >= WINDOW + 2 * STEP
                && !score.strong(0.15, 0.92)
                && self
                    .pending
                    .as_chunks::<64>()
                    .0
                    .iter()
                    .any(|b| b.iter().all(|&s| s == 0.));
            if !uncertain {
                return self.send(n - WINDOW + STEP, self.current(), emit);
            }
        }
        if n >= WINDOW + STEP
            && changed
            && (score.strong(0.75, 0.997) || repeated && score.strong(0.20, 0.965))
        {
            let recent = self.score(&self.pending[n - 30 * FRAME..]);
            if recent.language == score.language
                && (recent.strong(0.15, 0.90) || score.strong(0.65, 0.995))
            {
                return self.switch(n, score.language, emit);
            }
        }
        if n >= WINDOW + 2 * STEP {
            self.send(STEP, self.current(), emit)?;
        }
        Ok(())
    }

    fn resolve(&mut self, keep: usize, emit: &mut Emit<'_>) -> Result<()> {
        // The previous onset decision may already have sent part of this pause.
        let n = self.pending.len().saturating_sub(keep);
        let end = self.pending.len().saturating_sub(self.quiet);
        match self.phase {
            Phase::Onset(start) if end >= start + MIN_EVIDENCE => {
                let duration = end - start;
                let score = self.score(&self.pending[start..end]);
                if score.enough(duration / FRAME)
                    || (self.active.is_none() && duration >= 14 * FRAME && score.strong(0.15, 0.94))
                    || (self.active.is_none() && duration >= 25 * FRAME && score.strong(0.06, 0.85))
                    || (duration >= STABLE_SPEECH && score.strong(0.15, 0.95))
                    || (self.changing
                        && duration >= ONSET_PROBES[0] * FRAME
                        && score.strong(0.20, 0.985))
                {
                    self.active = Some(score.language);
                }
            }
            Phase::Speech if end >= 24 * FRAME => {
                let score = self.score(&self.pending[end.saturating_sub(WINDOW)..end]);
                if score.language != self.current() && score.strong(0.55, 0.99) {
                    return self.switch(n, score.language, emit);
                }
            }
            _ => {}
        }
        // A weak first syllable followed by a hesitation can still be
        // decoded together with the next word. Stop always drains it now.
        if keep > 0
            && self.start_sample == 0
            && self.active.is_none()
            && self.pending.len() < SILENT_LEAD
        {
            return Ok(());
        }
        self.send(n, self.current(), emit)
    }

    fn current(&self) -> &'static str {
        self.active.unwrap_or(self.fallback)
    }

    fn score(&self, audio: &[f32]) -> Score {
        let raw = self.models.language_probabilities(&self.lid, audio);
        let probabilities = self.lid.restrict(&raw, &LANGUAGES);
        let [a, b] = self.indices.map(|i| probabilities[i]);
        let probability = a.max(b);
        Score {
            language: LANGUAGES[usize::from(b > a)],
            probability,
            share: probability / (a + b).max(f32::MIN_POSITIVE),
        }
    }

    fn switch(&mut self, n: usize, language: &'static str, emit: &mut Emit<'_>) -> Result<()> {
        // Prefer a low-energy word boundary in the overlap. The original
        // samples on both sides are sent once, with no edits or crossfade.
        // Protect a full initial probe of the new language from being
        // attached to the old decoder, even if a later pause is quieter.
        let before = n.saturating_sub(ONSET_PROBES[0] * FRAME).min(4 * STEP);
        let old = before >= 20 * FRAME
            && self.score(&self.pending[..20 * FRAME]).language == self.current();
        let cut = if old {
            short_pause(&self.pending[..n], before)
                .or_else(|| level_change(&self.pending[..n], before))
                .unwrap_or_else(|| quietest(&self.pending, 12 * FRAME, before))
        } else {
            quietest(&self.pending, 0, before.min(14 * FRAME))
        };
        self.send(cut, self.current(), emit)?;
        self.active = Some(language);
        self.changing = false;
        self.send(n - cut, language, emit)
    }

    fn send(&mut self, n: usize, language: &'static str, emit: &mut Emit<'_>) -> Result<()> {
        if n != 0 {
            if let Err(err) = emit(SpeechChunk {
                language,
                start_sample: self.start_sample,
                pcm: &self.pending[..n],
            }) {
                self.phase = Phase::Ended;
                self.pending.clear();
                return Err(err);
            }
            self.pending.drain(..n);
            self.start_sample += n as u64;
        }
        Ok(())
    }
}

// A sustained level change helps locate a speaker boundary when one source
// is much quieter. Compare up to 288 ms on each side. This only places the
// probe or cut in the original PCM. The decision itself belongs to TinyLID.
fn level_change(samples: &[f32], before: usize) -> Option<usize> {
    let mut energy = [0.; (WINDOW + 2 * STEP) / FRAME];
    for (power, frame) in energy.iter_mut().zip(samples.as_chunks::<FRAME>().0) {
        *power = frame.iter().map(|v| v * v).sum::<f32>() + 1e-8;
    }
    let mut best = 40.; // about 16 dB in power
    let mut cut = None;
    let limit = (before / FRAME).min(energy.len() - 9);
    for i in 3..limit {
        let left = energy[i.saturating_sub(9)..i].iter().sum::<f32>() / i.min(9) as f32;
        let right = energy[i..i + 9].iter().sum::<f32>() / 9.;
        let jump = (left / right).max(right / left);
        if jump > best {
            best = jump;
            cut = Some(i * FRAME);
        }
    }
    cut
}

// With similar levels on both sides, a short fade between words
// is a better boundary than a longer pause after the new speaker's
// first word. Only scan for this after TinyLID confirms a switch.
fn short_pause(samples: &[f32], before: usize) -> Option<usize> {
    const EDGE: usize = 12 * FRAME;
    const BLOCK: usize = FRAME / 8; // 4 ms
    let energy = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
    let left = energy(&samples[..EDGE]);
    let right = energy(&samples[samples.len() - EDGE..]);
    if left.max(right) > 40. * left.min(right) {
        return None;
    }
    // At least 8 ms below both -60 dBFS and the quieter side by 30 dB.
    let threshold = (left.min(right) / (EDGE as f32 * 1000.)).min(1e-6) * BLOCK as f32;
    let mut quiet = 0;
    for (i, block) in samples[EDGE..before]
        .as_chunks::<BLOCK>()
        .0
        .iter()
        .enumerate()
    {
        if energy(block) < threshold {
            quiet += 1;
        } else if quiet >= 2 {
            return Some(EDGE + i * BLOCK - quiet * BLOCK / 2);
        } else {
            quiet = 0;
        }
    }
    None
}

// Use 8 ms resolution only when placing an actual cut.
fn quietest(samples: &[f32], from: usize, to: usize) -> usize {
    const BLOCK: usize = FRAME / 4;
    samples[from..to]
        .as_chunks::<BLOCK>()
        .0
        .iter()
        .enumerate()
        .map(|(i, block)| {
            (
                from + i * BLOCK + BLOCK / 2,
                block.iter().map(|v| v * v).sum::<f32>(),
            )
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map_or(0, |(offset, _)| offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_absolute_confidence_cannot_force_a_language() {
        let weak = Score {
            language: "en",
            probability: 0.001,
            share: 1.,
        };
        let ambiguous = Score {
            language: "ru",
            probability: 0.50,
            share: 0.51,
        };
        for frames in ONSET_PROBES {
            assert!(!weak.enough(frames));
            assert!(!ambiguous.enough(frames));
        }
    }

    #[test]
    fn first_vote_following_a_pause_cannot_reuse_a_weak_previous_language() {
        let previous = Score {
            language: "ru",
            probability: 0.68,
            share: 0.983,
        };
        assert!(!previous.accept_onset(ONSET_PROBES[0], Some("ru"), false));
        assert!(previous.accept_onset(ONSET_PROBES[1], Some("ru"), false));

        let next = Score {
            language: "en",
            probability: 0.3,
            share: 0.998,
        };
        assert!(!next.accept_onset(ONSET_PROBES[1], Some("ru"), true));
        assert!(!next.accept_onset(ONSET_PROBES[2], Some("ru"), false));
        assert!(next.accept_onset(ONSET_PROBES[2], Some("ru"), true));
    }

    #[test]
    fn short_quiet_boundary_preserves_the_new_utterance() {
        let mut pcm = [0.2; FRAME * 4];
        pcm[FRAME..FRAME + 128].fill(0.001);
        pcm[3 * FRAME..].fill(0.);
        assert_eq!(quietest(&pcm, 0, 3 * FRAME), FRAME + 64);
        assert_eq!(quietest(&pcm, 0, 0), 0);
    }

    #[test]
    fn first_short_pause_precedes_an_internal_word_gap() {
        let mut pcm = vec![0.12; WINDOW + 2 * STEP];
        let before = 32 * FRAME;
        pcm[13 * FRAME..13 * FRAME + 64].fill(0.);
        assert_eq!(short_pause(&pcm, before), None);
        pcm[15 * FRAME..16 * FRAME].fill(0.0001);
        pcm[24 * FRAME..30 * FRAME].fill(0.);
        assert_eq!(short_pause(&pcm, before), Some(15 * FRAME + FRAME / 2));
        // A large level difference is handled by level_change instead.
        pcm[32 * FRAME..].fill(0.001);
        assert_eq!(short_pause(&pcm, before), None);
    }

    #[test]
    fn level_boundary_is_symmetric_and_requires_a_sustained_change() {
        let mut pcm = vec![0.1; WINDOW];
        assert_eq!(level_change(&pcm, 24 * FRAME), None);
        for (a, b) in [(0.5, 0.01), (0.01, 0.5)] {
            pcm[..12 * FRAME].fill(a);
            pcm[12 * FRAME..].fill(b);
            assert_eq!(level_change(&pcm, 24 * FRAME), Some(12 * FRAME));
            assert_eq!(level_change(&pcm, 0), None);
        }
    }

    #[test]
    #[ignore = "requires the pinned speech and language models"]
    fn pause_already_sent_with_the_first_decision_cannot_be_sent_twice() {
        let model = crate::studio::SpeechModel::Files("../.build/Models".into())
            .load()
            .unwrap();
        let lid = super::super::DetectorModel::Files("../.build/Models".into())
            .load()
            .unwrap();
        let mut detector = StreamingDetector::new(&model, lid, "en").unwrap();
        detector.phase = Phase::Speech;
        detector.active = Some("ru");
        detector.quiet = PAUSE - FRAME;
        detector.start_sample = 32 * FRAME as u64;
        detector
            .push(&[0.; FRAME], |_| panic!("pause exceeded pending audio"))
            .unwrap();
        let mut emitted = 0;
        detector
            .finish(|chunk| {
                assert_eq!(
                    (chunk.start_sample, chunk.language),
                    (32 * FRAME as u64, "ru")
                );
                emitted += chunk.pcm.len();
                Ok(())
            })
            .unwrap();
        assert_eq!(emitted, FRAME);
    }
}
