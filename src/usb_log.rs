//! Log output over the Pico's USB port.
//!
//! The board shows up on the PC as a USB serial port (COMx on Windows,
//! `/dev/ttyACM0` on Linux). Open it with any serial terminal (PuTTY, the
//! Arduino serial monitor, `screen`...) to see what the firmware is doing.
//! The baud rate setting doesn't matter.
//!
//! Lines are queued in RAM and sent from the USB interrupt, so logging never
//! blocks. Whatever was logged before the terminal was opened is kept, up to
//! [`QUEUE_LEN`] bytes, so the boot messages aren't lost.
//!
//! # References
//!
//! - `log` crate: <https://docs.rs/log/0.4/log/>
//! - `usbd-serial`: <https://docs.rs/usbd-serial/0.2/usbd_serial/>
//! - rp2040-hal USB serial example:
//!   <https://github.com/rp-rs/rp-hal/blob/main/rp2040-hal-examples/src/bin/usb.rs>

use core::cell::RefCell;
use core::fmt::{self, Write};

use critical_section::Mutex;
use log::{Level, LevelFilter, Log, Metadata, Record};
use rp_pico::hal::{clocks::UsbClock, pac, pac::interrupt, usb::UsbBus};
use usb_device::{class_prelude::UsbBusAllocator, prelude::*};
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
}

static USB: Mutex<RefCell<Option<Usb>>> = Mutex::new(RefCell::new(None));
static QUEUE: Mutex<RefCell<Queue>> = Mutex::new(RefCell::new(Queue::new()));

/// Starts the USB serial port and installs it as the `log` backend.
pub fn init(
    regs: pac::USBCTRL_REGS,
    dpram: pac::USBCTRL_DPRAM,
    clock: UsbClock,
    resets: &mut pac::RESETS,
) {
    let bus = cortex_m::singleton!(: UsbBusAllocator<UsbBus> =
        UsbBusAllocator::new(UsbBus::new(regs, dpram, clock, true, resets)))
    .unwrap();

    let serial = SerialPort::new(bus);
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
        .device_class(usbd_serial::USB_CLASS_CDC)
        .build();

    critical_section::with(|cs| USB.borrow_ref_mut(cs).replace(Usb { device, serial }));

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
            if let Some(usb) = USB.borrow_ref_mut(cs).as_mut() {
                usb.send(&mut queue);
            }
        });
    }

    fn flush(&self) {}
}
