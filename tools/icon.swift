// Draws the icon of the app: the candle stub that Sonya reads by in Crime and Punishment, where the
// app's name comes from. Writes every size a Mac asks for: swift tools/icon.swift OUT.iconset
import AppKit

let folder = CommandLine.arguments[1]
try FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: true)

func ink(_ hex: Int) -> NSColor {
    let part = { (shift: Int) in CGFloat(hex >> shift & 0xFF) / 255 }
    return NSColor(deviceRed: part(16), green: part(8), blue: part(0), alpha: 1)
}

/// From a point on: six numbers are a curve, as in an SVG, and two are a line.
func shape(_ x: CGFloat, _ y: CGFloat, _ steps: [[CGFloat]]) -> NSBezierPath {
    let path = NSBezierPath()
    path.move(to: NSPoint(x: x, y: y))
    for step in steps {
        let points = stride(from: 0, to: step.count, by: 2).map { NSPoint(x: step[$0], y: step[$0 + 1]) }
        if points.count == 3 {
            path.curve(to: points[2], controlPoint1: points[0], controlPoint2: points[1])
        } else {
            path.line(to: points[0])
        }
    }
    return path
}

// Around the foot of the wick, with y going down.
let wax = shape(-112, 40, [
    [-112, 14, -84, 6, -50, 14], [-24, 20, -14, 26, 4, 24], [34, 20, 60, 2, 88, 6], [104, 8, 112, 20, 112, 40],
    [112, 300], [-112, 300],
])
let drip = shape(46, 26, [
    [62, 34, 60, 60, 60, 96], [60, 176], [60, 206, 104, 206, 104, 176], [104, 60], [104, 34, 74, 14, 46, 26],
])
let flame = shape(8, -330, [
    [28, -250, 92, -196, 92, -112], [92, -52, 50, -22, 0, -22], [-50, -22, -92, -52, -92, -112],
    [-92, -190, -18, -232, 8, -330],
])
let core = shape(4, -178, [
    [14, -140, 44, -116, 44, -78], [44, -46, 24, -30, 0, -30], [-24, -30, -44, -46, -44, -78],
    [-44, -114, -8, -134, 4, -178],
])
let wick = shape(0, 26, [[-2, 0, 4, -30, 0, -62]])
wick.lineCapStyle = .round
wick.lineWidth = 15

func draw(_ pixels: Int) -> Data {
    let image = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
    // On the grid that Apple gives for an icon: 1024 wide, with a margin of 100.
    let place = NSAffineTransform()
    place.scale(by: CGFloat(pixels) / 1024)
    place.concat()
    let tile = NSBezierPath(roundedRect: NSRect(x: 100, y: 100, width: 824, height: 824), xRadius: 185, yRadius: 185)
    ink(0x14100E).setFill()
    tile.fill()
    tile.addClip()
    let candle = NSAffineTransform()
    candle.translateX(by: 512, yBy: 398)
    candle.scaleX(by: 1.4, yBy: -1.4)
    candle.concat()
    let small = pixels <= 32 // where the drip is a stain, and the wick blurs the flame
    ink(0xF4E6C3).setFill()
    wax.fill()
    ink(0xFF9D2B).setFill()
    flame.fill()
    ink(0xFFE39A).setFill()
    core.fill()
    if !small {
        ink(0xDCC79A).setFill()
        drip.fill()
        ink(0x8A6A45).setStroke()
        wick.stroke()
    }
    return image.representation(using: .png, properties: [:])!
}

for size in [16, 32, 128, 256, 512] {
    try draw(size).write(to: URL(fileURLWithPath: "\(folder)/icon_\(size)x\(size).png"))
    try draw(2 * size).write(to: URL(fileURLWithPath: "\(folder)/icon_\(size)x\(size)@2x.png"))
}
