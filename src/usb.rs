//! The Pico's USB port shows up as a serial port for the debug log
//!
//! Both share one USB connection (a composite device). On the PC the board
//! shows up as a serial port (COMx on Windows, `/dev/ttyACM0` on Linux).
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
use rp_pico::hal::{clocks::UsbClock, pac, pac::interrupt, usb::UsbBus};
use usb_device::{
    class_prelude::*,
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
// USB DEVICE
// =============================================================================

struct Usb {
    device: UsbDevice<'static, UsbBus>,
    serial: SerialPort<'static, UsbBus>,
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
        self.state = state;
    }
}

static USB: Mutex<RefCell<Option<Usb>>> = Mutex::new(RefCell::new(None));
static QUEUE: Mutex<RefCell<Queue>> = Mutex::new(RefCell::new(Queue::new()));

/// Starts USB (log serial port and drive) and installs the serial port as
/// the `log` backend.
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

    // 2e8a:0009 is Raspberry Pi's ID for the Pico SDK's USB serial port, so
    // the host treats us like any other Pico serial device. `lsusb` prints the
    // name it has for that ID; our strings below show up in `lsusb -v`,
    // `dmesg` and /dev/serial/by-id/.
    let device = UsbDeviceBuilder::new(bus, UsbVidPid(0x2E8A, 0x0009))
        .strings(&[StringDescriptors::default()
            .manufacturer("WishmakerDongle")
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
            if usb.device.poll(&mut [&mut usb.serial]) {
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
        !(metadata.level() <= Level::Warn)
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
