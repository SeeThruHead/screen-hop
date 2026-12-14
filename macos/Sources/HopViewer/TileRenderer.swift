import HopWire
import Metal
import QuartzCore

public enum RendererError: Error {
  case noMetalDevice
  case noCommandQueue
}

public final class TileRenderer: @unchecked Sendable {
  public let layer: CAMetalLayer
  private let device: MTLDevice
  private let queue: MTLCommandQueue
  private let texture = Guarded<MTLTexture?>(nil)

  public init() throws {
    guard let device = MTLCreateSystemDefaultDevice() else { throw RendererError.noMetalDevice }
    guard let queue = device.makeCommandQueue() else { throw RendererError.noCommandQueue }
    self.device = device
    self.queue = queue
    self.layer = TileRenderer.makeLayer(device: device)
  }

  static func makeLayer(device: MTLDevice) -> CAMetalLayer {
    let layer = CAMetalLayer()
    layer.device = device
    layer.pixelFormat = .bgra8Unorm
    layer.framebufferOnly = false
    layer.contentsGravity = .resizeAspect
    layer.isOpaque = true
    layer.displaySyncEnabled = false
    layer.maximumDrawableCount = 3
    layer.backgroundColor = CGColor(gray: 0, alpha: 1)
    return layer
  }

  public func show(_ batch: TileBatch) {
    guard let target = canvas(width: batch.width, height: batch.height) else { return }
    batch.body.withUnsafeBytes { body in
      batch.tiles.forEach { tile in
        guard let base = body.baseAddress else { return }
        target.replace(
          region: MTLRegionMake2D(tile.rect.x, tile.rect.y, tile.rect.width, tile.rect.height),
          mipmapLevel: 0, withBytes: base + tile.offset, bytesPerRow: tile.rect.width * FrameWire.bytesPerPixel)
      }
    }
    present(target)
  }

  private func canvas(width: Int, height: Int) -> MTLTexture? {
    texture.update { current in
      if let current, current.width == width, current.height == height { return (current, current) }
      let made = makeTexture(width: width, height: height)
      if made != nil { layer.drawableSize = CGSize(width: width, height: height) }
      return (made, made)
    }
  }

  private func makeTexture(width: Int, height: Int) -> MTLTexture? {
    let descriptor = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: .bgra8Unorm, width: max(width, 1), height: max(height, 1), mipmapped: false)
    descriptor.usage = [.shaderRead]
    descriptor.storageMode = .shared
    return device.makeTexture(descriptor: descriptor)
  }

  private func present(_ source: MTLTexture) {
    guard let drawable = layer.nextDrawable() else { return }
    guard drawable.texture.width == source.width, drawable.texture.height == source.height else { return }
    guard let commands = queue.makeCommandBuffer(), let blit = commands.makeBlitCommandEncoder() else { return }
    blit.copy(from: source, to: drawable.texture)
    blit.endEncoding()
    commands.present(drawable)
    commands.commit()
  }
}
