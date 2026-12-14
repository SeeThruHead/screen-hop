use std::process::ExitCode;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_registry, wl_shm, wl_shm::WlShm,
    wl_shm_pool::WlShmPool, wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::canvas::Size;
use crate::shm::{At, SlotRequest, Slots};

const CELL_WIDTH: u32 = 8;
const CELL_HEIGHT: u32 = 16;

pub fn pixel(x: u32, y: u32) -> [u8; 4] {
    let cell = scramble(x / CELL_WIDTH, y / CELL_HEIGHT);
    let column = x % CELL_WIDTH;
    let row = y % CELL_HEIGHT;
    let stroke = row > 2 && row < 13 && column < 6 && (cell >> ((row - 3) * 6 + column)) & 1 == 1;
    let band = (y / (CELL_HEIGHT * 4)) % 6;
    let paper = [
        [250, 250, 250],
        [235, 244, 255],
        [255, 246, 230],
        [30, 30, 36],
        [240, 255, 240],
        [255, 236, 244],
    ][band as usize];
    let ink = match band {
        3 => [235, 235, 235],
        _ => [
            scramble_channel(cell, 0),
            scramble_channel(cell, 8),
            scramble_channel(cell, 16),
        ],
    };
    let [blue, green, red] = match stroke {
        true => ink,
        false => paper,
    };
    [blue, green, red, 255]
}

pub fn pixels(size: Size) -> Vec<u8> {
    (0..size.height)
        .flat_map(|y| (0..size.width).flat_map(move |x| pixel(x, y)))
        .collect()
}

fn scramble(x: u32, y: u32) -> u64 {
    let seed = (u64::from(x) << 32 | u64::from(y)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mixed = (seed ^ (seed >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed ^ (mixed >> 32)
}

fn scramble_channel(cell: u64, shift: u32) -> u8 {
    u8::try_from((cell >> (40 + shift / 2)) & 0x7F).unwrap_or(0)
}

struct Pattern {
    shm: WlShm,
    surface: WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    proposed: Option<Size>,
    shown: Option<(Size, Slots)>,
    qh: QueueHandle<Pattern>,
    closed: bool,
}

pub fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hop-pattern: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let connection = Connection::connect_to_env().map_err(|error| error.to_string())?;
    let (globals, mut queue) =
        registry_queue_init::<Pattern>(&connection).map_err(|error| error.to_string())?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 4..=6, ()).map_err(|e| e.to_string())?;
    let shm: WlShm = globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
    let wm_base: xdg_wm_base::XdgWmBase =
        globals.bind(&qh, 1..=5, ()).map_err(|e| e.to_string())?;
    let surface = compositor.create_surface(&qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    toplevel.set_app_id("screen-hop-pattern".to_owned());
    toplevel.set_title("screen-hop pattern".to_owned());
    toplevel.set_fullscreen(None);
    surface.commit();
    let mut pattern = Pattern {
        shm,
        surface,
        xdg_surface,
        proposed: None,
        shown: None,
        qh: qh.clone(),
        closed: false,
    };
    std::iter::repeat(())
        .try_for_each(|()| match pattern.closed {
            true => Err(String::new()),
            false => queue
                .blocking_dispatch(&mut pattern)
                .map(|_| ())
                .map_err(|error| error.to_string()),
        })
        .or_else(|error| match error.is_empty() {
            true => Ok(()),
            false => Err(error),
        })
}

impl Pattern {
    fn configured(&mut self, serial: u32) {
        self.xdg_surface.ack_configure(serial);
        let size = self.proposed.unwrap_or(Size::new(1280, 720));
        let unchanged = self.shown.as_ref().is_some_and(|(shown, _)| *shown == size);
        if unchanged {
            return self.surface.commit();
        }
        let slots = Slots::new(SlotRequest {
            shm: &self.shm,
            qh: &self.qh,
            size,
            count: 1,
            format: wl_shm::Format::Xrgb8888,
            tag: |_| (),
        });
        let Ok(slots) = slots else {
            self.closed = true;
            return;
        };
        if slots
            .write(
                At {
                    slot: 0,
                    x: 0,
                    y: 0,
                },
                &pixels(size),
            )
            .is_err()
        {
            self.closed = true;
            return;
        }
        self.surface.attach(Some(&slots.slots[0].buffer), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.surface.commit();
        self.shown
            .replace((size, slots))
            .into_iter()
            .for_each(|(_, old)| old.destroy());
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Pattern {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Pattern: ignore WlCompositor);
delegate_noop!(Pattern: ignore WlShm);
delegate_noop!(Pattern: ignore WlShmPool);
delegate_noop!(Pattern: ignore WlBuffer);
delegate_noop!(Pattern: ignore WlSurface);

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Pattern {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Pattern {
    fn event(
        pattern: &mut Self,
        _: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            pattern.configured(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Pattern {
    fn event(
        pattern: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                pattern.proposed = u32::try_from(width)
                    .ok()
                    .zip(u32::try_from(height).ok())
                    .filter(|(width, height)| *width > 0 && *height > 0)
                    .map(|(width, height)| Size::new(width, height));
            }
            xdg_toplevel::Event::Close => pattern.closed = true,
            _ => {}
        }
    }
}
