import AppKit
let bundle = CommandLine.arguments.dropFirst().first ?? "dist/Kanata GUI.app"
let canvas=NSBitmapImageRep(bitmapDataPlanes:nil,pixelsWide:1680,pixelsHigh:650,bitsPerSample:8,samplesPerPixel:4,hasAlpha:true,isPlanar:false,colorSpaceName:.deviceRGB,bytesPerRow:0,bitsPerPixel:0)!
let ctx=NSGraphicsContext(bitmapImageRep:canvas)!
NSGraphicsContext.current=ctx
ctx.cgContext.scaleBy(x:2,y:2)
func color(_ h:Int)->NSColor{NSColor(srgbRed:CGFloat(h>>16)/255,green:CGFloat(h>>8&255)/255,blue:CGFloat(h&255)/255,alpha:1)}
func rect(_ y:Int,_ h:Int,_ hex:Int){color(hex).setFill();NSRect(x:0,y:y,width:840,height:h).fill()}
rect(0,325,0xf7f6f9);rect(0,47,0x25242b);rect(94,1,0xe7e4eb)
func label(_ text:String, x:CGFloat, y:CGFloat, size:CGFloat, color:NSColor, weight:NSFont.Weight){let s=NSAttributedString(string:text,attributes:[.font:NSFont.systemFont(ofSize:size,weight:weight),.foregroundColor:color]);s.draw(at:NSPoint(x:x-s.size().width/2,y:y))}
for (index,name) in ["Sakura","Ink","Pearl","Pixel"].enumerated(){
 let x=CGFloat(117+index*202)
 var image=NSImage(contentsOfFile:"\(bundle)/Contents/Resources/\(name).icns")!
 func icon(_ size:CGFloat,_ y:CGFloat){image.draw(in:NSRect(x:x-size/2,y:y,width:size,height:size),from:.zero,operation:.sourceOver,fraction:1)}
 ctx.saveGraphicsState();ctx.cgContext.setShadow(offset:CGSize(width:0,height:-2),blur:5,color:color(0x31182e).withAlphaComponent(0.15).cgColor);icon(118,171);ctx.restoreGraphicsState()
 label(name,x:x,y:119,size:17,color:color(0x26222b),weight:.semibold)
 icon(20,61);icon(20,14)
 image=NSImage(contentsOfFile:"\(bundle)/Contents/Resources/\(name)Paused.icns")!
 ctx.saveGraphicsState();ctx.cgContext.translateBy(x:42,y:0);icon(20,61);icon(20,14);ctx.restoreGraphicsState()
}
ctx.flushGraphics();try canvas.representation(using:.png,properties:[:])!.write(to:URL(fileURLWithPath:"target/Kanata-Icons.png"))