//! A rolling, ready-to-open project for interrupted recordings. A dedicated
//! writer is fed the common flushed WAV position, never audio or live drafts.
//! A failed update leaves the last complete checkpoint in place.
use super::{Control, Cue, Mode, Result, Track, archive, export};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
};

const HOUR: u64 = 3_600_000;
const FAILED: &str = "Не удалось сохранить промежуточный проект.";

#[derive(Default)]
pub(super) struct Recovery {
    last: Option<PathBuf>,
}

impl Recovery {
    pub fn listen(&mut self, dir: &Path, control: &Control, tracks: &[Track], rx: Receiver<u64>) {
        for through in rx {
            let cues = control
                .lock()
                .cues
                .iter()
                .filter(|c| c.end <= through)
                .cloned()
                .collect::<Vec<_>>();
            // Checkpoints are optional. Normal recording, the WAV headers
            // and the final export do not depend on this file.
            let _ = self.save(dir, through, tracks, &cues);
        }
    }

    fn save(&mut self, dir: &Path, through: u64, tracks: &[Track], cues: &[Cue]) -> Result<()> {
        let data = archive::encode(Mode::Record, through, tracks, cues, true)?;
        let name = format!("recovery-{through:012}.dicktator");
        let path = dir.join(&name);
        if path.try_exists().map_err(|_| FAILED)? {
            return Err(FAILED);
        }
        let partial = format!("{name}.part");
        export::write_file(dir, &partial, &data)?;
        let tmp = dir.join(partial);
        if fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(tmp);
            return Err(FAILED);
        }
        self.clear();
        self.last = Some(path);
        Ok(())
    }

    pub fn clear(&mut self) {
        if let Some(path) = self.last.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn flushed(path: &Path) -> Option<u64> {
    if !archive::regular_file(path) {
        return None;
    }
    // The app's PCM16 files have a short header. Never scan a whole user
    // supplied file to find a data chunk while opening a project.
    let reader = hound::WavReader::new(File::open(path).ok()?.take(128)).ok()?;
    let spec = reader.spec();
    if !(8_000..=192_000).contains(&spec.sample_rate)
        || !(1..=2).contains(&spec.channels)
        || spec.bits_per_sample != 16
    {
        return None;
    }
    let ms = 1_000 * u64::from(reader.duration()) / u64::from(spec.sample_rate);
    (ms <= HOUR).then_some(ms)
}

/// WAV headers update much more often than the transcript. Include the
/// later audio, even if the last checkpoint was just before an hour boundary.
pub(super) fn duration(dir: &Path, tracks: usize, saved: u64) -> u64 {
    let first = saved.saturating_sub(1) / HOUR;
    (0..tracks)
        .map(|track| {
            let mut end = saved;
            for part in first..=first + 1 {
                let path = dir.join(export::wave_name(track, part as usize + 1));
                let Some(ms) = flushed(&path) else { break };
                end = end.max(part * HOUR + ms);
                if ms < HOUR {
                    break;
                }
            }
            end
        })
        .min()
        .unwrap_or(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{Studio, export::Wave};

    #[test]
    fn interrupted_recording_is_playable_and_failed_checkpoints_keep_the_previous_one() {
        let dir = export::create_folder(&std::env::temp_dir()).unwrap();
        let mut recovery = Recovery::default();
        let tracks = [Track {
            name: "Player".into(),
            language: "en".into(),
        }];
        let cues = [Cue {
            start: 10,
            end: 800,
            original: "Good morning.".into(),
            translated: "Доброе утро.".into(),
            ..Default::default()
        }];
        let mut wav = Wave::new(&dir, 0, 16000, 1).unwrap();
        wav.write(&vec![0.25; 16_000]).unwrap();
        assert_eq!(wav.flushed_ms(), 1000);
        recovery.save(&dir, 1000, &tracks, &cues).unwrap();
        let first = recovery.last.clone().unwrap();
        wav.write(&vec![0.25; 32_000]).unwrap();
        wav.finish().unwrap();
        let foreign = dir.join("recovery-000000002000.dicktator");
        fs::write(&foreign, "keep").unwrap();
        assert!(recovery.save(&dir, 2000, &tracks, &cues).is_err());
        assert_eq!(fs::read_to_string(&foreign).unwrap(), "keep");

        let session = Studio::open_project(&first).unwrap();
        let status = session.snapshot();
        assert!(status.restored.unwrap().recovery);
        assert_eq!(status.duration_ms, 3000);
        assert_eq!(session.cues(), cues);
        let mut player = session.playback(2500, None).unwrap();
        let mut audio = [0.; 1024];
        assert_eq!(player.read(&mut audio).unwrap(), 512);
        assert!(audio.iter().any(|v| *v > 0.2));
        drop(player);
        recovery.save(&dir, 3000, &tracks, &cues).unwrap();
        assert!(!first.exists());
        let latest = recovery.last.clone().unwrap();
        assert!(latest.is_file());
        archive::save(&dir, Mode::Record, 3000, &tracks, &cues).unwrap();
        recovery.clear();
        assert!(!latest.exists());
        assert!(foreign.exists());
        assert!(
            !Studio::open_project(&dir.join(archive::NAME))
                .unwrap()
                .snapshot()
                .restored
                .unwrap()
                .recovery
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
