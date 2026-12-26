// Prints "visible", "covered" or "missing" for the largest normal window of a process.
import CoreGraphics
import Foundation

let pid = Int(CommandLine.arguments[1])!
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as! [[String: Any]]
var above: [CGRect] = []
var answer = "missing"
for window in list where window["kCGWindowLayer"] as? Int == 0 {
    let bounds = CGRect(dictionaryRepresentation: window["kCGWindowBounds"] as! CFDictionary)!
    if window["kCGWindowOwnerPID"] as? Int == pid {
        let covered = above.contains { $0.intersects(bounds) }
        answer = "\(covered ? "covered" : "visible") \(Int(bounds.width))x\(Int(bounds.height)) at \(Int(bounds.minX)),\(Int(bounds.minY))"
        break
    }
    above.append(bounds)
}
print(answer)
