import AppKit
let a = CommandLine.arguments
let pb = NSPasteboard.general
pb.clearContents()
pb.setString(try! String(contentsOfFile: a[1] + ".html", encoding: .utf8), forType: .html)
pb.setString(try! String(contentsOfFile: a[1] + ".txt", encoding: .utf8), forType: .string)
print("clipboard set", pb.string(forType: .html)!.count)
