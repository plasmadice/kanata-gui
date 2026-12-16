// Original vector redraws based on the pink K keycap at https://jtroo.github.io/.
// Build only. All coordinates are on a 1024 pt grid, measured from the top left.
import AppKit

let space = CGColorSpace(name: CGColorSpace.sRGB)!
func rgb(_ hex: Int) -> CGColor {
    CGColor(colorSpace: space, components: [CGFloat(hex >> 16)/255, CGFloat(hex >> 8 & 255)/255, CGFloat(hex & 255)/255, 1])!
}
func roundRect(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat) -> CGPath {
    CGPath(roundedRect: CGRect(x:x, y:y, width:w, height:h), cornerWidth:r, cornerHeight:r, transform:nil)
}
func poly(_ points: [(CGFloat, CGFloat)]) -> CGPath {
    let p = CGMutablePath(); p.addLines(between: points.map { CGPoint(x:$0.0,y:$0.1) }); p.closeSubpath(); return p
}
func draw(_ c: CGContext, _ design: String, small: Bool) {
    func fill(_ path: CGPath, _ color: Int) {
        c.addPath(path); c.setFillColor(rgb(color)); c.fillPath()
    }
    func shade(_ path: CGPath, _ top: Int, _ bottom: Int) {
        c.saveGState(); c.addPath(path); c.clip()
        let box = path.boundingBoxOfPath
        let grad = CGGradient(colorsSpace:space, colors:[rgb(top),rgb(bottom)] as CFArray, locations:nil)!
        c.drawLinearGradient(grad, start:CGPoint(x:box.midX,y:box.minY), end:CGPoint(x:box.midX,y:box.maxY), options:[])
        c.restoreGState()
    }
    func letter(_ color: Int, lift: CGFloat, weight: CGFloat) {
        c.saveGState(); c.translateBy(x:512,y:512-lift)
        let scale: CGFloat = small ? 1.14 : 1
        c.scaleBy(x:scale,y:scale)
        let t = weight + (small ? 13 : 0)
        fill(poly([(-175,-214),(-175+t,-214),(-175+t,2),(91,-214),(94+t*1.23,-214),(14,-24),(105+t*1.15,214),(91,214),(-54,42),(-175+t,81),(-175+t,214),(-175,214)]),color)
        c.restoreGState()
    }
    switch design {
    case "Sakura":
        // Tapered walls and the slightly bowed face carry the favicon's silhouette.
        let body = CGMutablePath()
        body.move(to: CGPoint(x:300,y:112)); body.addLine(to:CGPoint(x:724,y:112))
        body.addQuadCurve(to:CGPoint(x:861,y:227),control:CGPoint(x:842,y:112))
        body.addLine(to:CGPoint(x:927,y:730))
        body.addCurve(to:CGPoint(x:772,y:910), control1:CGPoint(x:945,y:847), control2:CGPoint(x:887,y:910))
        body.addLine(to:CGPoint(x:252,y:910))
        body.addCurve(to:CGPoint(x:97,y:730), control1:CGPoint(x:137,y:910), control2:CGPoint(x:79,y:847))
        body.addLine(to:CGPoint(x:163,y:227));body.addQuadCurve(to:CGPoint(x:300,y:112),control:CGPoint(x:182,y:112));body.closeSubpath()
        shade(body,0xffceee,0xd66baf)
        c.saveGState();c.addPath(body);c.clip()
        shade(poly([(214,620),(810,620),(944,908),(80,908)]),0xf390c7,0xffb8de)
        c.restoreGState()
        let face = CGMutablePath()
        face.move(to:CGPoint(x:311,y:113));face.addQuadCurve(to:CGPoint(x:713,y:113),control:CGPoint(x:512,y:138))
        face.addQuadCurve(to:CGPoint(x:853,y:246),control:CGPoint(x:856,y:102))
        face.addLine(to:CGPoint(x:853,y:594));face.addQuadCurve(to:CGPoint(x:737,y:717),control:CGPoint(x:853,y:703))
        face.addQuadCurve(to:CGPoint(x:287,y:717),control:CGPoint(x:512,y:746))
        face.addQuadCurve(to:CGPoint(x:171,y:594),control:CGPoint(x:171,y:703));face.addLine(to:CGPoint(x:171,y:246))
        face.addQuadCurve(to:CGPoint(x:311,y:113),control:CGPoint(x:168,y:102));face.closeSubpath()
        shade(face,0xfff4fc,0xffd6f2)
        letter(0xa52672,lift:84,weight:82)
    case "Ink":
        shade(roundRect(100,100,824,824,187),0x48414f,0x15121a)
        shade(roundRect(118,115,788,771,171),0x37313f,0x211e29)
        letter(0xffb8e3,lift:26,weight:98)
        if !small { fill(roundRect(427,779,170,24,12),0xf8afd8) }
    case "Pearl":
        shade(roundRect(100,100,824,824,187),0xfffafa,0xcfc6d2)
        shade(roundRect(104,100,816,756,184),0xffffff,0xf7f1f6)
        if !small {
            c.addPath(roundRect(171,168,682,622,134));c.setLineWidth(14);c.setStrokeColor(rgb(0xe2d4de));c.strokePath()
        }
        letter(0xc93074,lift:33,weight:70)
    case "Pixel":
        let outline = poly([(192,96),(832,96),(832,160),(896,160),(896,224),(928,224),(928,800),(864,800),(864,864),(800,864),(800,928),(224,928),(224,864),(160,864),(160,800),(96,800),(96,224),(128,224),(128,160),(192,160)])
        fill(outline,0x4a387b)
        fill(poly([(192,96),(832,96),(832,160),(896,160),(896,672),(832,672),(832,736),(768,736),(768,800),(256,800),(256,736),(192,736),(192,672),(128,672),(128,160),(192,160)]),0xac95fa)
        fill(poly([(192,96),(832,96),(832,160),(896,160),(896,608),(832,608),(832,672),(768,672),(768,736),(256,736),(256,672),(192,672),(192,608),(128,608),(128,160),(192,160)]),0xe3d5ff)
        let rows = ["1100011","1100110","1101100","1111000","1101100","1100110","1100011"]
        for (y,line) in rows.enumerated(){for (x,pix) in line.enumerated() where pix == "1" {
            c.setFillColor(rgb(0x352556));c.fill(CGRect(x:288+x*64,y:192+y*64,width:64,height:64))
        }}
    default: fatalError("Unknown design")
    }
}
let output = URL(fileURLWithPath:CommandLine.arguments[1],isDirectory:true)
for name in ["Sakura","Ink","Pearl","Pixel"].flatMap({ [$0, $0 + "Paused"] }) {
    let dir=output.appendingPathComponent("\(name).iconset")
    try FileManager.default.createDirectory(at:dir,withIntermediateDirectories:true)
    for pt in [16,32,128,256,512] {
        for scale in 1...2 {
            let size=pt*scale
            let c=CGContext(data:nil,width:size,height:size,bitsPerComponent:8,bytesPerRow:0,space:space,bitmapInfo:CGImageAlphaInfo.premultipliedLast.rawValue)!
            c.translateBy(x:0,y:CGFloat(size));c.scaleBy(x:CGFloat(size)/1024,y:-CGFloat(size)/1024)
            draw(c,name.replacingOccurrences(of:"Paused",with:""),small:pt==16)
            if name.hasSuffix("Paused") {
                let diameter: CGFloat = pt <= 32 ? 528 : 388
                c.saveGState()
                c.translateBy(x:1000-diameter,y:1000-diameter)
                c.scaleBy(x:diameter/400,y:diameter/400)
                c.setFillColor(rgb(0xffffff)); c.fillEllipse(in:CGRect(x:0,y:0,width:400,height:400))
                c.setFillColor(rgb(0x231d32)); c.fillEllipse(in:CGRect(x:22,y:22,width:356,height:356))
                c.setFillColor(rgb(0xffffff))
                for x in [112,218] { c.addPath(roundRect(CGFloat(x),105,70,190,14)); c.fillPath() }
                c.restoreGState()
            }
            let rep=NSBitmapImageRep(cgImage:c.makeImage()!)
            let file="icon_\(pt)x\(pt)"+(scale==2 ? "@2x":"")+".png"
            try rep.representation(using:.png,properties:[:])!.write(to:dir.appendingPathComponent(file))
        }
    }
}