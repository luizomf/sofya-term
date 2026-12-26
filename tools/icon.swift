// Draws the icon of the app: a black slab, 4 by 9, standing in the light so that it shows on a
// dark Dock as well. Writes every size a Mac asks for: swift tools/icon.swift OUT.iconset
import AppKit

let folder = CommandLine.arguments[1]
try FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: true)

func draw(_ pixels: Int) -> Data {
    let image = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
    // On the grid that Apple gives for an icon: 1024 wide, with a margin of 100.
    let scale = NSAffineTransform()
    scale.scale(by: CGFloat(pixels) / 1024)
    scale.concat()
    let tile = NSBezierPath(roundedRect: NSRect(x: 100, y: 100, width: 824, height: 824), xRadius: 185, yRadius: 185)
    let light = [NSColor(white: 0.56, alpha: 1), NSColor(white: 0.93, alpha: 1)]
    NSGradient(colors: light)!.draw(in: tile, angle: 90)
    NSColor.black.setFill()
    NSRect(x: 380, y: 215, width: 264, height: 594).fill()
    return image.representation(using: .png, properties: [:])!
}

for size in [16, 32, 128, 256, 512] {
    try draw(size).write(to: URL(fileURLWithPath: "\(folder)/icon_\(size)x\(size).png"))
    try draw(2 * size).write(to: URL(fileURLWithPath: "\(folder)/icon_\(size)x\(size)@2x.png"))
}
