// Draws the DMG window background: arrows from TieZ to Applications and a
// short hint. The layout matches the DMG window in src-tauri/tauri.macos.conf.json
// (660×400, app icon at 180,150, Applications at 480,150, 128 pt icons).
// Finder's title and status bars cover about 60 pt, so the hint stays above
// y = 330.
//
//   swift scripts/build-dmg-background.swift
//
// Writes src-tauri/macos/dmg-background.tiff with 1× and 2× images, so the
// window stays sharp on Retina displays.
import AppKit

let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
let output = root.appendingPathComponent("src-tauri/macos/dmg-background.tiff")
let temporary = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
try FileManager.default.createDirectory(at: temporary, withIntermediateDirectories: true)
defer { try? FileManager.default.removeItem(at: temporary) }

let width: CGFloat = 660
let height: CGFloat = 400
let appX: CGFloat = 180
let applicationsX: CGFloat = 480
let iconY: CGFloat = 150

func color(_ hex: UInt32) -> NSColor {
    NSColor(srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1)
}

func drawCentered(_ text: String, font: NSFont, color: NSColor, centerY: CGFloat) {
    let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
    let size = (text as NSString).size(withAttributes: attributes)
    // AppKit's origin is bottom-left; the layout above is top-left like Finder.
    let origin = NSPoint(x: (width - size.width) / 2, y: height - centerY - size.height / 2)
    (text as NSString).draw(at: origin, withAttributes: attributes)
}

func render(scale: CGFloat, to url: URL) throws {
    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(width * scale), pixelsHigh: Int(height * scale),
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else {
        fatalError("Could not create the bitmap")
    }
    rep.size = NSSize(width: width, height: height)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)

    // Light, slightly warm background with a soft vertical fade.
    NSGradient(starting: color(0xFAFAF8), ending: color(0xEDEDEA))!
        .draw(in: NSRect(x: 0, y: 0, width: width, height: height), angle: -90)

    // Three chevrons between the icons, fading in toward Applications.
    let y = height - iconY
    let middle = (appX + applicationsX) / 2
    let gap: CGFloat = 26
    let armX: CGFloat = 11  // 15 pt arms at about 43°
    let armY: CGFloat = 10
    for index in 0..<3 {
        let tipX = middle + armX / 2 + CGFloat(index - 1) * gap
        let chevron = NSBezierPath()
        chevron.lineWidth = 4
        chevron.lineCapStyle = .round
        chevron.lineJoinStyle = .round
        chevron.move(to: NSPoint(x: tipX - armX, y: y + armY))
        chevron.line(to: NSPoint(x: tipX, y: y))
        chevron.line(to: NSPoint(x: tipX - armX, y: y - armY))
        color(0x8F8F8A).withAlphaComponent(0.35 + 0.3 * CGFloat(index)).setStroke()
        chevron.stroke()
    }

    drawCentered("把 TieZ 拖进「应用程序」",
                 font: NSFont.systemFont(ofSize: 18, weight: .medium),
                 color: color(0x2A2A28), centerY: 268)
    drawCentered("將 TieZ 拖進「應用程式」",
                 font: NSFont.systemFont(ofSize: 13, weight: .regular),
                 color: color(0x6E6E6A), centerY: 293)
    drawCentered("Drag TieZ into Applications",
                 font: NSFont.systemFont(ofSize: 13, weight: .regular),
                 color: color(0x6E6E6A), centerY: 312)

    NSGraphicsContext.restoreGraphicsState()
    guard let png = rep.representation(using: .png, properties: [:]) else {
        fatalError("Could not encode the PNG")
    }
    try png.write(to: url)
}

let oneX = temporary.appendingPathComponent("background.png")
let twoX = temporary.appendingPathComponent("background@2x.png")
try render(scale: 1, to: oneX)
try render(scale: 2, to: twoX)

let tiffutil = Process()
tiffutil.executableURL = URL(fileURLWithPath: "/usr/bin/tiffutil")
tiffutil.arguments = ["-cathidpicheck", oneX.path, twoX.path, "-out", output.path]
try tiffutil.run()
tiffutil.waitUntilExit()
guard tiffutil.terminationStatus == 0 else { fatalError("tiffutil failed") }
print("Wrote \(output.path)")
