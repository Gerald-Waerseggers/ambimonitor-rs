//! The way to the strip. To Windows it is an input device (HID) that takes and sends reports of its own kind.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::IO::CancelSynchronousIo;

use crate::Result;
use crate::color::Rgb;
use crate::protocol::{self, Command, Info, Message, Report, Section};

/// Part of the strip's name in Windows. Its other half (`mi_01`) is the keyboard that it also is.
const DEVICE: &str = "vid_1a86&pid_fe07&mi_00";
/// SyncLight's name for LED strips for monitors. Its other devices look the same from outside, but take other messages.
const MODEL: &str = "000501";
/// How long to wait for an answer. The strip works through what it gets one report after the other. That takes a moment
/// at most while it shows colours, up to 110 ms for each while it plays an effect, and 220 ms while it is off.
const PATIENCE: Duration = Duration::from_millis(400);
/// In some effects the strip misses what comes right after its answer.
const BREATH: Duration = Duration::from_millis(5);

/// What the strip does by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Somebody pressed the button on its cable: whether the lights should follow the screen.
    Button { sync: bool },
    /// It was unplugged.
    Gone,
}

pub struct Strip {
    pub info: Info,
    device: Box<dyn Write + Send>,
    answers: Receiver<Message>,
    /// The number of the last message.
    id: u8,
    reader: Option<JoinHandle<()>>,
}

impl Strip {
    /// Finds the strip. It passes on what the strip does by itself, from another thread.
    pub fn open(tell: impl Fn(Signal) + Clone + Send + 'static) -> Result<Self> {
        let mut problem = "The strip is not connected".to_owned();
        for path in paths() {
            match Self::connect(&path, tell.clone()) {
                Ok(strip) if strip.info.model == MODEL => return Ok(strip),
                Ok(strip) => problem = format!("This program does not know the device {}", strip.info.model),
                Err(error) => problem = error,
            }
        }
        Err(problem)
    }

    fn connect(path: &str, tell: impl Fn(Signal) + Send + 'static) -> Result<Self> {
        // Two, because writing to one would wait until somebody has something to read.
        let open = |options: &OpenOptions| options.open(path).map_err(|error| format!("Could not open it: {error}"));
        let to = open(OpenOptions::new().write(true))?;
        let from = open(OpenOptions::new().read(true))?;
        let (sender, answers) = sync_channel(8);
        let reader = thread::spawn(move || listen(from, &sender, tell));

        let mut strip = Self::over(to, answers, Info { model: String::new(), size: 0, leds: 0, version: [0; 3] });
        strip.reader = Some(reader);
        match strip.ask(Command::Info)? {
            Some(Message::Answer { info: Some(info), .. }) => {
                strip.info = info;
                Ok(strip)
            }
            _ => Err("The strip does not answer".into()),
        }
    }

    /// A strip that is reached in some other way.
    pub fn over(device: impl Write + Send + 'static, answers: Receiver<Message>, info: Info) -> Self {
        Self { info, device: Box::new(device), answers, id: 0, reader: None }
    }

    /// Sends a command and returns the number that it got.
    pub fn send(&mut self, command: Command) -> Result<u8> {
        self.id = self.id % 254 + 1;
        for report in protocol::reports(&command.message(self.id)) {
            self.device.write_all(&report).map_err(|error| format!("The strip stopped listening: {error}"))?;
        }
        Ok(self.id)
    }

    /// Sends a command until the strip answers, and returns the answer. This must not be used for the commands that never
    /// get one: [`Command::Colors`], [`Command::Sync`] and [`Command::Loudness`].
    pub fn ask(&mut self, command: Command) -> Result<Option<Message>> {
        let mut sent = Vec::new();
        for _ in 0..3 {
            sent.push(self.send(command)?);
            let deadline = Instant::now() + PATIENCE;
            // There may be older answers, which nobody waited for.
            while let Ok(message) = self.answers.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                if matches!(&message, Message::Answer { id, .. } if sent.contains(id)) {
                    thread::sleep(BREATH);
                    return Ok(Some(message));
                }
            }
        }
        Ok(None)
    }

    /// Shows colours that stay.
    pub fn show(&mut self, sections: &[Section]) -> Result<()> {
        // SyncLight switches off what comes after the last LED.
        let rest = Section { first: self.info.leds.saturating_add(1), color: Rgb::BLACK, last: 254 };
        self.send(Command::Colors(&[sections, &[rest]].concat())).map(drop)
    }

    /// Makes the strip quick again after it was off. It is as soon as it shows a colour, and nobody sees black.
    pub fn wake_up(&mut self) -> Result<()> {
        self.show(&[Section { first: 1, color: Rgb::BLACK, last: self.info.leds }])
    }

    pub fn switch_off(&mut self) -> Result<()> {
        // Older ones do not know the command.
        if self.info.version >= [1, 8, 0] { self.ask(Command::Off).map(drop) } else { self.wake_up() }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        let Some(reader) = self.reader.take() else { return };
        // It waits for the strip, which may never send anything again.
        let deadline = Instant::now() + Duration::from_secs(1);
        while !reader.is_finished() && Instant::now() < deadline {
            _ = unsafe { CancelSynchronousIo(HANDLE(reader.as_raw_handle())) };
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Takes in what the strip sends until it is unplugged.
fn listen(mut device: File, answers: &SyncSender<Message>, tell: impl Fn(Signal)) {
    let mut report: Report = [0; 65];
    while device.read_exact(&mut report).is_ok() {
        match Message::read(&report) {
            Some(Message::Button { sync }) => tell(Signal::Button { sync }),
            // Most of the time nobody waits for one, and then it does not matter.
            Some(answer) => _ = answers.try_send(answer),
            None => {}
        }
    }
    tell(Signal::Gone);
}

/// The devices that may be the strip, as files that can be opened.
fn paths() -> Vec<String> {
    let mut list = Vec::new();
    unsafe {
        let mut size = 0;
        let present = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if CM_Get_Device_Interface_List_SizeW(&mut size, &GUID_DEVINTERFACE_HID, None, present) != CR_SUCCESS {
            return Vec::new();
        }
        list.resize(size as usize, 0);
        if CM_Get_Device_Interface_ListW(&GUID_DEVINTERFACE_HID, None, &mut list, present) != CR_SUCCESS {
            return Vec::new();
        }
    }
    let paths = list.split(|unit| *unit == 0).map(String::from_utf16_lossy);
    paths.filter(|path| path.to_lowercase().contains(DEVICE)).collect()
}
