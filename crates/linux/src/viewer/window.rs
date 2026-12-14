use std::collections::BTreeMap;

use hop_policy::MachineName;
use wayland_client::QueueHandle;
use wayland_client::protocol::{
    wl_compositor::WlCompositor, wl_seat::WlSeat, wl_shm, wl_shm::WlShm,
    wl_subcompositor::WlSubcompositor, wl_subsurface::WlSubsurface, wl_surface::WlSurface,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::WpFractionalScaleV1,
};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
    zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1,
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel, xdg_wm_base::XdgWmBase,
};

use super::Viewer;
use super::button;
use super::damage::DamageLog;
use super::seat::Part;
use crate::canvas::{Canvas, Layout, RowSpan, Size, ViewRect};
use crate::hyprland::window_title;
use crate::shm::{At, Painted, SlotRequest, Slots};

const APP_ID: &str = "screen-hop";
const SLOTS: usize = 2;
const UNSCALED: u32 = 120;
const FALLBACK_SIZE: Size = Size {
    width: 1280,
    height: 720,
};

pub struct Globals {
    pub compositor: WlCompositor,
    pub subcompositor: WlSubcompositor,
    pub shm: WlShm,
    pub wm_base: XdgWmBase,
    pub viewporter: Option<WpViewporter>,
    pub fractional: Option<WpFractionalScaleManagerV1>,
    pub inhibit: Option<ZwpKeyboardShortcutsInhibitManagerV1>,
    pub cursor_shape: Option<WpCursorShapeManagerV1>,
    pub seat: Option<WlSeat>,
}

#[derive(Debug, Clone)]
pub struct SurfaceTag {
    pub peer: MachineName,
    pub part: Part,
}

#[derive(Debug, Clone)]
pub struct BufferTag {
    pub peer: MachineName,
    pub pool: u64,
    pub slot: usize,
}

struct BackButton {
    surface: WlSurface,
    subsurface: WlSubsurface,
    viewport: Option<WpViewport>,
    slots: Option<Slots>,
}

pub struct Window {
    peer: MachineName,
    surface: WlSurface,
    xdg_surface: XdgSurface,
    toplevel: XdgToplevel,
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
    inhibitor: Option<ZwpKeyboardShortcutsInhibitorV1>,
    button: BackButton,
    pending_size: Option<Size>,
    logical: Size,
    scale120: u32,
    configured: bool,
    slots: Option<Slots>,
    pool: u64,
    frame_pending: bool,
    pointer: Option<(f64, f64)>,
    presented: Option<Painted>,
    force: bool,
}

pub struct Presented {
    pub generation: u64,
    pub had_picture: bool,
}

impl Window {
    pub fn open(globals: &Globals, qh: &QueueHandle<Viewer>, peer: &MachineName) -> Window {
        let tag = |part| SurfaceTag {
            peer: peer.clone(),
            part,
        };
        let surface = globals.compositor.create_surface(qh, tag(Part::Picture));
        let xdg_surface = globals.wm_base.get_xdg_surface(&surface, qh, peer.clone());
        let toplevel = xdg_surface.get_toplevel(qh, peer.clone());
        toplevel.set_app_id(APP_ID.to_owned());
        toplevel.set_title(window_title(peer));
        toplevel.set_fullscreen(None);
        let viewport = globals
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&surface, qh, ()));
        let fractional = globals
            .fractional
            .as_ref()
            .map(|manager| manager.get_fractional_scale(&surface, qh, peer.clone()));
        let inhibitor = globals
            .inhibit
            .as_ref()
            .zip(globals.seat.as_ref())
            .map(|(manager, seat)| manager.inhibit_shortcuts(&surface, seat, qh, ()));
        let button_surface = globals.compositor.create_surface(qh, tag(Part::BackButton));
        let subsurface = globals
            .subcompositor
            .get_subsurface(&button_surface, &surface, qh, ());
        let button_viewport = globals
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&button_surface, qh, ()));
        surface.commit();
        Window {
            peer: peer.clone(),
            surface,
            xdg_surface,
            toplevel,
            viewport,
            fractional,
            inhibitor,
            button: BackButton {
                surface: button_surface,
                subsurface,
                viewport: button_viewport,
                slots: None,
            },
            pending_size: None,
            logical: FALLBACK_SIZE,
            scale120: UNSCALED,
            configured: false,
            slots: None,
            pool: 0,
            frame_pending: false,
            pointer: None,
            presented: None,
            force: true,
        }
    }

    pub fn close(self) {
        self.slots.into_iter().for_each(Slots::destroy);
        self.button.slots.into_iter().for_each(Slots::destroy);
        self.button.viewport.iter().for_each(WpViewport::destroy);
        self.button.subsurface.destroy();
        self.button.surface.destroy();
        self.inhibitor
            .iter()
            .for_each(ZwpKeyboardShortcutsInhibitorV1::destroy);
        self.fractional
            .iter()
            .for_each(WpFractionalScaleV1::destroy);
        self.viewport.iter().for_each(WpViewport::destroy);
        self.toplevel.destroy();
        self.xdg_surface.destroy();
        self.surface.destroy();
    }

    pub fn propose_size(&mut self, width: i32, height: i32) {
        let proposed = u32::try_from(width).ok().zip(u32::try_from(height).ok());
        self.pending_size = proposed
            .filter(|(width, height)| *width > 0 && *height > 0)
            .map(|(width, height)| Size::new(width, height));
    }

    pub fn configure(&mut self, serial: u32) {
        self.xdg_surface.ack_configure(serial);
        self.logical = self.pending_size.unwrap_or(self.logical);
        self.configured = true;
        self.force = true;
    }

    pub fn set_scale120(&mut self, scale120: u32) {
        if scale120 != self.scale120 {
            self.scale120 = scale120.max(1);
            self.force = true;
        }
    }

    pub fn set_integer_scale(&mut self, factor: i32) {
        let scale = u32::try_from(factor).unwrap_or(1).max(1);
        if self.fractional.is_none() {
            self.set_scale120(scale * UNSCALED);
        }
    }

    pub fn frame_done(&mut self) {
        self.frame_pending = false;
    }

    pub fn released(&mut self, tag: &BufferTag) {
        let current = tag.pool == self.pool;
        if let Some(slot) = self
            .slots
            .as_mut()
            .filter(|_| current)
            .and_then(|slots| slots.slots.get_mut(tag.slot))
        {
            slot.busy = false;
        }
    }

    pub fn present_soon(&mut self) {
        self.force = true;
    }

    pub fn point_at(&mut self, logical_x: f64, logical_y: f64) -> (f64, f64) {
        let physical = (self.to_physical(logical_x), self.to_physical(logical_y));
        self.pointer = Some(physical);
        physical
    }

    pub fn physical_scale(&self) -> f64 {
        f64::from(self.effective_scale120()) / f64::from(UNSCALED)
    }

    pub fn layout(&self, canvas: &Canvas) -> Layout {
        let view = self.physical_size();
        let centre = (f64::from(view.width) / 2.0, f64::from(view.height) / 2.0);
        Layout::following(canvas.size(), view, self.pointer.unwrap_or(centre))
    }

    pub fn paint(
        &mut self,
        canvas: &Canvas,
        damage: &DamageLog,
        qh: &QueueHandle<Viewer>,
        shm: &WlShm,
    ) -> std::io::Result<Option<Presented>> {
        if !self.configured || self.frame_pending {
            return Ok(None);
        }
        let layout = self.layout(canvas);
        let dirty = self.force
            || self.presented.is_none_or(|presented| {
                presented.generation != damage.generation() || presented.layout != layout
            });
        if !dirty {
            return Ok(None);
        }
        self.ensure_buffers(qh, shm)?;
        let Some(slots) = self.slots.as_mut() else {
            return Ok(None);
        };
        let Some(slot) = slots.free_slot() else {
            return Ok(None);
        };
        let rects = rects_to_write(slots.slots[slot].painted, layout, damage);
        Repaint {
            slots,
            slot,
            canvas,
            layout,
        }
        .write(&rects)?;
        let painted = Painted {
            generation: damage.generation(),
            layout,
        };
        slots.slots[slot].busy = true;
        slots.slots[slot].painted = Some(painted);
        self.surface.attach(Some(&slots.slots[slot].buffer), 0, 0);
        rects.iter().for_each(|rect| {
            self.surface.damage_buffer(
                i32::try_from(rect.x).unwrap_or(0),
                i32::try_from(rect.y).unwrap_or(0),
                i32::try_from(rect.width).unwrap_or(0),
                i32::try_from(rect.height).unwrap_or(0),
            )
        });
        self.surface.frame(qh, self.peer.clone());
        self.surface.commit();
        self.presented = Some(painted);
        self.force = false;
        self.frame_pending = true;
        Ok(Some(Presented {
            generation: painted.generation,
            had_picture: canvas.size() != Size::default(),
        }))
    }

    fn effective_scale120(&self) -> u32 {
        match self.viewport {
            Some(_) => self.scale120,
            None => (self.scale120 / UNSCALED).max(1) * UNSCALED,
        }
    }

    fn to_physical(&self, logical: f64) -> f64 {
        logical * self.physical_scale()
    }

    fn physical_size(&self) -> Size {
        let scale = self.effective_scale120();
        let physical = |logical: u32| (logical * scale + UNSCALED / 2) / UNSCALED;
        Size::new(physical(self.logical.width), physical(self.logical.height))
    }

    fn ensure_buffers(&mut self, qh: &QueueHandle<Viewer>, shm: &WlShm) -> std::io::Result<()> {
        let size = self.physical_size();
        let current = self.slots.as_ref().is_some_and(|slots| slots.size == size);
        if current {
            return Ok(());
        }
        self.slots.take().into_iter().for_each(Slots::destroy);
        self.pool += 1;
        let pool = self.pool;
        let peer = self.peer.clone();
        self.slots = Some(Slots::new(SlotRequest {
            shm,
            qh,
            size,
            count: SLOTS,
            format: wl_shm::Format::Xrgb8888,
            tag: |slot| BufferTag {
                peer: peer.clone(),
                pool,
                slot,
            },
        })?);
        self.size_surface();
        self.place_back_button(qh, shm)
    }

    fn size_surface(&self) {
        match &self.viewport {
            Some(viewport) => {
                viewport.set_destination(
                    i32::try_from(self.logical.width).unwrap_or(1),
                    i32::try_from(self.logical.height).unwrap_or(1),
                );
                self.surface.set_buffer_scale(1);
            }
            None => self
                .surface
                .set_buffer_scale(i32::try_from(self.effective_scale120() / UNSCALED).unwrap_or(1)),
        }
    }

    fn place_back_button(&mut self, qh: &QueueHandle<Viewer>, shm: &WlShm) -> std::io::Result<()> {
        let side = (button::LOGICAL_SIDE * self.effective_scale120()).div_ceil(UNSCALED);
        let peer = self.peer.clone();
        let slots = Slots::new(SlotRequest {
            shm,
            qh,
            size: Size::new(side, side),
            count: 1,
            format: wl_shm::Format::Argb8888,
            tag: |slot| BufferTag {
                peer: peer.clone(),
                pool: 0,
                slot,
            },
        })?;
        slots.write(
            At {
                slot: 0,
                x: 0,
                y: 0,
            },
            &button::pixels(side),
        )?;
        let x = self
            .logical
            .width
            .saturating_sub(button::LOGICAL_SIDE + button::LOGICAL_MARGIN);
        self.button.subsurface.set_position(
            i32::try_from(x).unwrap_or(0),
            i32::try_from(button::LOGICAL_MARGIN).unwrap_or(0),
        );
        match &self.button.viewport {
            Some(viewport) => {
                let logical = i32::try_from(button::LOGICAL_SIDE).unwrap_or(1);
                viewport.set_destination(logical, logical);
            }
            None => self
                .button
                .surface
                .set_buffer_scale(i32::try_from(self.effective_scale120() / UNSCALED).unwrap_or(1)),
        }
        self.button
            .surface
            .attach(Some(&slots.slots[0].buffer), 0, 0);
        self.button.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.button.surface.commit();
        self.button
            .slots
            .replace(slots)
            .into_iter()
            .for_each(Slots::destroy);
        Ok(())
    }
}

fn rects_to_write(painted: Option<Painted>, layout: Layout, damage: &DamageLog) -> Vec<ViewRect> {
    painted
        .filter(|painted| painted.layout == layout)
        .and_then(|painted| damage.since(painted.generation))
        .map(|rects| {
            rects
                .into_iter()
                .filter_map(|rect| layout.to_view(rect))
                .collect()
        })
        .unwrap_or_else(|| vec![layout.whole_view()])
}

struct Repaint<'a> {
    slots: &'a Slots,
    slot: usize,
    canvas: &'a Canvas,
    layout: Layout,
}

impl Repaint<'_> {
    fn write(&self, rects: &[ViewRect]) -> std::io::Result<()> {
        bands(rects).into_iter().try_for_each(|band| {
            let wide = band.width * 2 >= self.layout.view.width;
            match wide {
                true => self.write_whole_rows(band),
                false => self.write_row_spans(band),
            }
        })
    }

    fn write_whole_rows(&self, band: ViewRect) -> std::io::Result<()> {
        let rows: Vec<u8> = (band.y..band.y + band.height)
            .flat_map(|y| {
                self.layout.view_row(
                    self.canvas,
                    RowSpan {
                        y,
                        from_x: 0,
                        to_x: self.layout.view.width,
                    },
                )
            })
            .collect();
        let at = At {
            slot: self.slot,
            x: 0,
            y: band.y,
        };
        self.slots.write(at, &rows)
    }

    fn write_row_spans(&self, band: ViewRect) -> std::io::Result<()> {
        (band.y..band.y + band.height).try_for_each(|y| {
            let span = RowSpan {
                y,
                from_x: band.x,
                to_x: band.x + band.width,
            };
            let at = At {
                slot: self.slot,
                x: band.x,
                y,
            };
            self.slots
                .write(at, &self.layout.view_row(self.canvas, span))
        })
    }
}

fn bands(rects: &[ViewRect]) -> Vec<ViewRect> {
    rects
        .iter()
        .fold(BTreeMap::<(u32, u32), (u32, u32)>::new(), |spans, rect| {
            let key = (rect.y, rect.height);
            let right = rect.x + rect.width;
            let merged = spans.get(&key).map_or((rect.x, right), |(left, end)| {
                ((*left).min(rect.x), (*end).max(right))
            });
            spans.into_iter().chain([(key, merged)]).collect()
        })
        .into_iter()
        .map(|((y, height), (left, right))| ViewRect {
            x: left,
            y,
            width: right - left,
            height,
        })
        .collect()
}
