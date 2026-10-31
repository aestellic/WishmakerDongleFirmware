//! The Pico's USB port: a serial port for the log, and the SD card as a USB
//! drive.
//!
//! Both share one USB connection (a composite device). On the PC the board
//! shows up as a serial port (COMx on Windows, `/dev/ttyACM0` on Linux) and
//! as a removable drive.
//!
//! # Log
//!
//! Open the serial port with any terminal (PuTTY, the Arduino serial
//! monitor, `screen`...) to see what the firmware is doing. The baud rate
//! setting doesn't matter. Lines are queued in RAM and sent from the USB
//! interrupt, so logging never blocks. Whatever was logged before the
//! terminal was opened is kept, up to [`QUEUE_LEN`] bytes, so the boot
//! messages aren't lost.
//!
//! # Drive
//!
//! When nobody is using the SD card it sits in [`CARD`]. The main loop takes
//! it out for each GBA ([`take_sd_card`]) and puts it back afterwards
//! ([`give_sd_card`]). The USB interrupt serves the PC from there, but only
//! once the PC has been handed the card (see
//! `mb_adv_firmware::storage::usb_drive`), and while it has it
//! [`take_sd_card`] returns `None`.
//!
//! # References
//!
//! - `log` crate: <https://docs.rs/log/0.4/log/>
//! - `usbd-serial`: <https://docs.rs/usbd-serial/0.2/usbd_serial/>
//! - `usb-device` classes: <https://docs.rs/usb-device/0.3/usb_device/class/trait.UsbClass.html>
//! - rp2040-hal USB serial example:
//!   <https://github.com/rp-rs/rp-hal/blob/main/rp2040-hal-examples/src/bin/usb.rs>
//! - Interface Association Descriptors (composite devices with CDC):
//!   <https://www.usb.org/sites/default/files/iadclasscode_r10.pdf>

use core::cell::RefCell;
use core::fmt::{self, Write};

use critical_section::Mutex;
use log::{Level, LevelFilter, Log, Metadata, Record};
use mb_adv_firmware::storage::{
    usb_drive::{BulkPipe, UsbDrive, PACKET_LEN},
    SdCard,
};
use rp_pico::hal::{clocks::UsbClock, pac, pac::interrupt, usb::UsbBus};
use usb_device::{
    class_prelude::*,
    control::{Recipient, RequestType},
    prelude::*,
};
use usbd_serial::SerialPort;

const QUEUE_LEN: usize = 16 * 1024;

// =============================================================================
// QUEUE
// =============================================================================

struct Queue {
    buf: [u8; QUEUE_LEN],
    len: usize,
    /// Bytes thrown away because the queue was full.
    dropped: usize,
}

impl Queue {
    const fn new() -> Self {
        Self {
            buf: [0; QUEUE_LEN],
            len: 0,
            dropped: 0,
        }
    }

    fn consume(&mut self, n: usize) {
        self.buf.copy_within(n..self.len, 0);
        self.len -= n;
    }
}

impl Write for Queue {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let bytes = s.as_bytes();
        if self.len + bytes.len() > QUEUE_LEN {
            self.dropped += bytes.len();
        } else {
            self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
        }
        Ok(())
    }
}

// =============================================================================
// MASS STORAGE CLASS
// =============================================================================

const CLASS_MASS_STORAGE: u8 = 0x08;
const SUBCLASS_SCSI: u8 = 0x06;
const PROTOCOL_BULK_ONLY: u8 = 0x50;

// Class requests (Bulk-Only Transport, section 3).
const BULK_ONLY_RESET: u8 = 0xFF;
const GET_MAX_LUN: u8 = 0xFE;

/// The SD card while nobody is using it. See the module docs.
static CARD: Mutex<RefCell<Option<SdCard>>> = Mutex::new(RefCell::new(None));

/// The Mass Storage interface: two bulk endpoints in front of a
/// [`UsbDrive`].
struct MassStorage {
    interface: InterfaceNumber,
    bulk_in: EndpointIn<'static, UsbBus>,
    bulk_out: EndpointOut<'static, UsbBus>,
    drive: UsbDrive,
}

struct Pipe<'a> {
    bulk_in: &'a EndpointIn<'static, UsbBus>,
    bulk_out: &'a EndpointOut<'static, UsbBus>,
}

impl BulkPipe for Pipe<'_> {
    fn read(&mut self, packet: &mut [u8; PACKET_LEN]) -> Option<usize> {
        self.bulk_out.read(packet).ok()
    }

    fn write(&mut self, packet: &[u8]) -> bool {
        self.bulk_in.write(packet).is_ok()
    }

    fn stall(&mut self) {
        self.bulk_in.stall();
        self.bulk_out.stall();
    }
}

impl MassStorage {
    fn new(bus: &'static UsbBusAllocator<UsbBus>) -> Self {
        Self {
            interface: bus.interface(),
            bulk_in: bus.bulk(PACKET_LEN as u16),
            bulk_out: bus.bulk(PACKET_LEN as u16),
            drive: UsbDrive::new(),
        }
    }

    /// True if `req` is a class request for this interface.
    fn is_ours(&self, req: &control::Request) -> bool {
        req.request_type == RequestType::Class
            && req.recipient == Recipient::Interface
            && req.index == u8::from(self.interface) as u16
    }
}

impl UsbClass<UsbBus> for MassStorage {
    fn get_configuration_descriptors(
        &self,
        writer: &mut DescriptorWriter,
    ) -> usb_device::Result<()> {
        writer.interface(
            self.interface,
            CLASS_MASS_STORAGE,
            SUBCLASS_SCSI,
            PROTOCOL_BULK_ONLY,
        )?;
        writer.endpoint(&self.bulk_in)?;
        writer.endpoint(&self.bulk_out)
    }

    fn reset(&mut self) {
        self.drive.usb_reset();
    }

    fn control_in(&mut self, xfer: ControlIn<UsbBus>) {
        if self.is_ours(xfer.request()) && xfer.request().request == GET_MAX_LUN {
            // One logical unit, number 0.
            let _ = xfer.accept_with(&[0]);
        }
    }

    fn control_out(&mut self, xfer: ControlOut<UsbBus>) {
        if self.is_ours(xfer.request()) && xfer.request().request == BULK_ONLY_RESET {
            self.drive.mass_storage_reset();
            let _ = xfer.accept();
        }
    }

    fn poll(&mut self) {
        let mut pipe = Pipe {
            bulk_in: &self.bulk_in,
            bulk_out: &self.bulk_out,
        };
        critical_section::with(|cs| {
            self.drive.poll(&mut pipe, CARD.borrow_ref(cs).as_ref());
        });
    }
}

/// Takes the SD card for the firmware. `None` while the PC has it.
pub fn take_sd_card() -> Option<SdCard> {
    critical_section::with(|cs| {
        let pc_has_it = USB
            .borrow_ref(cs)
            .as_ref()
            .is_some_and(|usb| usb.storage.drive.pc_has_card());
        if pc_has_it {
            None
        } else {
            CARD.borrow_ref_mut(cs).take()
        }
    })
}

/// Puts the SD card back where the USB drive can use it.
pub fn give_sd_card(card: SdCard) {
    // Whoever uses it next starts by waking it up again, in case it was
    // swapped in the meantime.
    card.mark_card_uninit();
    critical_section::with(|cs| CARD.borrow_ref_mut(cs).replace(card));
}

// =============================================================================
// USB DEVICE
// =============================================================================

struct Usb {
    device: UsbDevice<'static, UsbBus>,
    serial: SerialPort<'static, UsbBus>,
    storage: MassStorage,
    /// Device state after the last poll, to spot changes.
    state: UsbDeviceState,
}

impl Usb {
    /// Sends as much of `queue` as the USB endpoint will take right now. The
    /// rest goes out from the interrupt once the PC has read this part.
    fn send(&mut self, queue: &mut Queue) {
        // DTR is set while a terminal has the port open. Until then, keep
        // everything queued.
        if !self.serial.dtr() {
            return;
        }
        while queue.len > 0 {
            match self.serial.write(&queue.buf[..queue.len]) {
                Ok(n) if n > 0 => queue.consume(n),
                _ => return,
            }
        }
        if queue.dropped > 0 {
            let dropped = queue.dropped;
            queue.dropped = 0;
            let _ = write!(queue, "[{} bytes of log lost]\r\n", dropped);
        }
    }

    /// Tells the drive when a PC sets us up, or the bus goes quiet. Bus
    /// resets reach it through `UsbClass::reset`.
    fn check_state(&mut self) {
        let state = self.device.state();
        if state == self.state {
            return;
        }
        match state {
            // Coming back from suspend isn't a new PC.
            UsbDeviceState::Configured if self.state != UsbDeviceState::Suspend => {
                self.storage.drive.usb_configured();
            }
            UsbDeviceState::Suspend => self.storage.drive.usb_suspended(),
            _ => {}
        }
        self.state = state;
    }
}

static USB: Mutex<RefCell<Option<Usb>>> = Mutex::new(RefCell::new(None));
static QUEUE: Mutex<RefCell<Queue>> = Mutex::new(RefCell::new(Queue::new()));

/// Starts USB (log serial port and drive) and installs the serial port as
/// the `log` backend. The drive is empty until [`give_sd_card`].
pub fn init(
    regs: pac::USBCTRL_REGS,
    dpram: pac::USBCTRL_DPRAM,
    clock: UsbClock,
    resets: &mut pac::RESETS,
) {
    let bus = cortex_m::singleton!(: UsbBusAllocator<UsbBus> =
        UsbBusAllocator::new(UsbBus::new(regs, dpram, clock, true, resets)))
    .unwrap();

    // The serial port goes first so it stays interface 0, which keeps the
    // Linux /dev/serial/by-id/ name the same as before the drive was added.
    let serial = SerialPort::new(bus);
    let storage = MassStorage::new(bus);

    // 2e8a:0009 is Raspberry Pi's ID for the Pico SDK's USB serial port, so
    // the host treats us like any other Pico serial device. `lsusb` prints the
    // name it has for that ID; our strings below show up in `lsusb -v`,
    // `dmesg` and /dev/serial/by-id/.
    let device = UsbDeviceBuilder::new(bus, UsbVidPid(0x2E8A, 0x0009))
        .strings(&[StringDescriptors::default()
            .manufacturer("mb_adv")
            .product("RPi_Pico_USB")
            .serial_number("0001")])
        .unwrap()
        // Serial port plus drive needs the IAD class codes. The new device
        // release number makes Windows set the device up from scratch rather
        // than reuse what it remembered for the serial-only version.
        .composite_with_iads()
        .device_release(0x0200)
        .build();

    critical_section::with(|cs| {
        USB.borrow_ref_mut(cs).replace(Usb {
            device,
            serial,
            storage,
            state: UsbDeviceState::Default,
        })
    });

    // SAFETY: called once at boot, before interrupts are on.
    unsafe {
        let _ = log::set_logger_racy(&LOGGER);
        log::set_max_level_racy(LevelFilter::Debug);
        pac::NVIC::unmask(pac::Interrupt::USBCTRL_IRQ);
    }
}

#[interrupt]
fn USBCTRL_IRQ() {
    critical_section::with(|cs| {
        if let Some(usb) = USB.borrow_ref_mut(cs).as_mut() {
            if usb.device.poll(&mut [&mut usb.serial, &mut usb.storage]) {
                // Nothing is read from the PC; just drain whatever was typed.
                let _ = usb.serial.read(&mut [0; 64]);
            }
            usb.check_state();
            usb.send(&mut QUEUE.borrow_ref_mut(cs));
        }
    });
}

// =============================================================================
// LOGGER
// =============================================================================

struct UsbLogger;

static LOGGER: UsbLogger = UsbLogger;

/// Milliseconds since boot, from the free-running hardware timer.
fn millis() -> u32 {
    // SAFETY: a read-only access to a counter register.
    let timer = unsafe { &*pac::TIMER::ptr() };
    timer.timerawl().read().bits() / 1000
}

impl Log for UsbLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        // The SD driver logs every retry at debug level, which buries
        // everything else. Only keep its warnings and errors.
        !(metadata.target().starts_with("embedded_sdmmc") && metadata.level() > Level::Warn)
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        critical_section::with(|cs| {
            let mut queue = QUEUE.borrow_ref_mut(cs);
            let _ = write!(
                queue,
                "{:>8} {:<5} {}\r\n",
                millis(),
                record.level(),
                record.args()
            );
            // From inside the USB interrupt (the drive logs from there) USB
            // is already borrowed; the interrupt sends the line on its way out.
            if let Ok(mut usb) = USB.borrow(cs).try_borrow_mut() {
                if let Some(usb) = usb.as_mut() {
                    usb.send(&mut queue);
                }
            }
        });
    }

    fn flush(&self) {}
}
