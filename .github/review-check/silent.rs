// Disposable fixture. Never opens a system device. The actual packet reader
// and stereo/mono dispatch are copied from the revision under test.
struct Silent(bool);

#[allow(non_snake_case)]
impl Silent {
    fn GetNextPacketSize(&mut self) -> Result<u32> {
        Ok(if std::mem::take(&mut self.0) { 0 } else { 160 })
    }

    fn GetBuffer(
        &self,
        data: &mut *mut u8,
        frames: &mut u32,
        flags: &mut u32,
        _: Option<&mut u64>,
        _: Option<&mut u64>,
    ) -> Result<()> {
        *data = ptr::null_mut();
        *frames = 160;
        *flags = (AUDCLNT_BUFFERFLAGS_SILENT.0 | AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0) as u32;
        Ok(())
    }

    fn ReleaseBuffer(&mut self, frames: u32) -> Result<()> {
        assert_eq!(frames, 160);
        self.0 = true;
        Ok(())
    }
}

pub struct Capture {
    reader: Silent,
    process: Option<super::process::Process>,
    received: bool,
    loopback: bool,
    pub channels: usize,
    pub rate: u32,
    stopped_at: Option<Instant>,
}

impl Capture {
    // KEEP_OPEN
    fn prepare_checked(
        source: &Source,
        _: bool,
        _: Option<&str>,
        requested: &impl Fn() -> bool,
    ) -> Result<Self> {
        if !requested() || !matches!(source, Source::Mic(_)) {
            return Err(E_ABORT.into());
        }
        Ok(Self {
            reader: Silent(false),
            process: None,
            received: false,
            loopback: false,
            channels: 1,
            rate: 16_000,
            stopped_at: None,
        })
    }
    pub fn is_microphone(&self) -> bool {
        true
    }
    pub fn start(&mut self) -> Result<()> {
        Ok(())
    }
    pub fn stop(&mut self) -> Result<()> {
        self.stopped_at = Some(Instant::now());
        Ok(())
    }
    // KEEP_READ
}
