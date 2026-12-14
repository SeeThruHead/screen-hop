use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;

use hop_codec::BYTES_PER_PIXEL;
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_shm, wl_shm::WlShm, wl_shm_pool::WlShmPool,
};
use wayland_client::{Dispatch, QueueHandle};

use crate::canvas::{Layout, Size};

pub fn shared_file(byte_len: usize) -> std::io::Result<File> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let file = match runtime {
        Some(directory) => tempfile::tempfile_in(directory)?,
        None => tempfile::tempfile()?,
    };
    file.set_len(u64::try_from(byte_len).unwrap_or(u64::MAX))?;
    Ok(file)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Painted {
    pub generation: u64,
    pub layout: Layout,
}

pub struct Slot {
    pub buffer: WlBuffer,
    pub busy: bool,
    pub painted: Option<Painted>,
}

pub struct SlotRequest<'a, State, Tagger> {
    pub shm: &'a WlShm,
    pub qh: &'a QueueHandle<State>,
    pub size: Size,
    pub count: usize,
    pub format: wl_shm::Format,
    pub tag: Tagger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub slot: usize,
    pub x: u32,
    pub y: u32,
}

pub struct Slots {
    file: File,
    pool: WlShmPool,
    pub size: Size,
    pub slots: Vec<Slot>,
}

impl Slots {
    pub fn new<State, Tag, Tagger>(
        request: SlotRequest<'_, State, Tagger>,
    ) -> std::io::Result<Slots>
    where
        State: Dispatch<WlShmPool, ()> + Dispatch<WlBuffer, Tag> + 'static,
        Tag: Send + Sync + 'static,
        Tagger: Fn(usize) -> Tag,
    {
        let size = request.size;
        let slot_bytes = size.byte_len();
        let file = shared_file(slot_bytes * request.count)?;
        let pool_bytes =
            i32::try_from(slot_bytes * request.count).map_err(std::io::Error::other)?;
        let pool = request
            .shm
            .create_pool(file.as_fd(), pool_bytes, request.qh, ());
        let stride = i32::try_from(size.width as usize * BYTES_PER_PIXEL).unwrap_or(i32::MAX);
        let slots = (0..request.count)
            .map(|index| Slot {
                buffer: pool.create_buffer(
                    i32::try_from(index * slot_bytes).unwrap_or(0),
                    i32::try_from(size.width).unwrap_or(0),
                    i32::try_from(size.height).unwrap_or(0),
                    stride,
                    request.format,
                    request.qh,
                    (request.tag)(index),
                ),
                busy: false,
                painted: None,
            })
            .collect();
        Ok(Slots {
            file,
            pool,
            size,
            slots,
        })
    }

    pub fn free_slot(&self) -> Option<usize> {
        self.slots.iter().position(|slot| !slot.busy)
    }

    pub fn write(&self, at: At, bytes: &[u8]) -> std::io::Result<()> {
        let stride = self.size.width as usize * BYTES_PER_PIXEL;
        let offset = at.slot * self.size.byte_len()
            + at.y as usize * stride
            + at.x as usize * BYTES_PER_PIXEL;
        self.file
            .write_all_at(bytes, u64::try_from(offset).unwrap_or(u64::MAX))
    }

    pub fn destroy(self) {
        self.slots.iter().for_each(|slot| slot.buffer.destroy());
        self.pool.destroy();
    }
}
