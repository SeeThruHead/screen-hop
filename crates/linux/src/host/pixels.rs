use wayland_client::protocol::wl_shm::Format;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Bgra,
    Rgba,
}

pub fn order_of(format: Format) -> Option<Order> {
    match format {
        Format::Argb8888 | Format::Xrgb8888 => Some(Order::Bgra),
        Format::Abgr8888 | Format::Xbgr8888 => Some(Order::Rgba),
        _ => None,
    }
}

pub fn to_bgra(pixels: Vec<u8>, shape: Shape, order: Order, upside_down: bool) -> Vec<u8> {
    let swapped = match order {
        Order::Bgra => pixels,
        Order::Rgba => pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|[red, green, blue, alpha]| [*blue, *green, *red, *alpha])
            .collect(),
    };
    match upside_down {
        false => swapped,
        true => swapped
            .chunks_exact(shape.stride.max(1) as usize)
            .rev()
            .flatten()
            .copied()
            .collect(),
    }
}
