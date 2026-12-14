use std::process::ExitCode;

use clap::Parser;
use hop::bench::reference::{self, SCROLL_PERIOD};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_registry, wl_shm,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

use crate::canvas::Size;
use crate::shm::{At, SlotRequest, Slots};

pub use hop::bench::reference::{pixel, pixels};

#[derive(Parser)]
#[command(
    name = "hop-pattern",
    about = "Show the fixed reference text pattern full screen, still or scrolling one cell row a frame"
)]
struct Options {
    #[arg(long)]
    scroll: bool,
}

struct Shown {
    size: Size,
    slots: Slots,
    step: usize,
}

struct Pattern {
    shm: WlShm,
    surface: WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    proposed: Option<Size>,
    shown: Option<Shown>,
    qh: QueueHandle<Pattern>,
    scroll: bool,
    closed: bool,
}

pub fn main() -> ExitCode {
    match run(Options::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hop-pattern: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: Options) -> Result<(), String> {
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
        scroll: options.scroll,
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
        let unchanged = self.shown.as_ref().is_some_and(|shown| shown.size == size);
        if unchanged {
            return self.surface.commit();
        }
        match self.rendered(size) {
            Ok(slots) => {
                self.shown
                    .replace(Shown {
                        size,
                        slots,
                        step: 0,
                    })
                    .into_iter()
                    .for_each(|old| old.slots.destroy());
                self.present(0);
            }
            Err(_) => self.closed = true,
        }
    }

    fn rendered(&self, size: Size) -> std::io::Result<Slots> {
        let count = match self.scroll {
            true => SCROLL_PERIOD as usize,
            false => 1,
        };
        let slots = Slots::new(SlotRequest {
            shm: &self.shm,
            qh: &self.qh,
            size,
            count,
            format: wl_shm::Format::Xrgb8888,
            tag: |index| index,
        })?;
        (0..count).try_for_each(|slot| {
            slots.write(
                At { slot, x: 0, y: 0 },
                &reference::scrolled(size, slot as u32),
            )
        })?;
        Ok(slots)
    }

    fn present(&mut self, slot: usize) {
        let Some(shown) = self.shown.as_mut() else {
            return;
        };
        shown.step = slot;
        shown.slots.slots[slot].busy = self.scroll;
        self.surface
            .attach(Some(&shown.slots.slots[slot].buffer), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        if self.scroll {
            self.surface.frame(&self.qh, ());
        }
        self.surface.commit();
    }

    fn next_frame(&mut self) {
        let Some(shown) = self.shown.as_ref() else {
            return;
        };
        let count = shown.slots.slots.len();
        let free = (1..=count)
            .map(|ahead| (shown.step + ahead) % count)
            .find(|slot| !shown.slots.slots[*slot].busy);
        match free {
            Some(slot) => self.present(slot),
            None => {
                self.surface.frame(&self.qh, ());
                self.surface.commit();
            }
        }
    }

    fn released(&mut self, slot: usize) {
        if let Some(entry) = self
            .shown
            .as_mut()
            .and_then(|shown| shown.slots.slots.get_mut(slot))
        {
            entry.busy = false;
        }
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
delegate_noop!(Pattern: ignore WlSurface);

impl Dispatch<WlBuffer, usize> for Pattern {
    fn event(
        pattern: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        slot: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            pattern.released(*slot);
        }
    }
}

impl Dispatch<WlCallback, ()> for Pattern {
    fn event(
        pattern: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            pattern.next_frame();
        }
    }
}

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
