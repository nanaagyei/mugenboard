import AppKit
import OpenBoardCore
import SwiftUI

/// Where the images in notes come from: a file's path for an attached one, and how far one on the web is.
struct NoteImageSource {
    var attached: (String) -> String? = { _ in nil }
    var web: (String) -> WebImageState = { _ in .off }
}

/// A diagram, table, or image in notes, and where it shows. The core finds and lays them out
/// (`core/src/picture.rs`); the editor keeps the room free and draws them.
struct ShownPicture {
    static let gap: CGFloat = 6
    /// A larger one is drawn smaller; its button opens it in full.
    static let maxHeight: CGFloat = 420

    let content: NotePictureContent
    let size: NSSize
    /// Whether it stands below its text, which shows because the caret is in it (or because it can't
    /// be drawn), or in place of its text.
    var isBelow: Bool
    /// The line it hangs on: the last of its text, or the first.
    var line: NSRange
    var image: NSImage?
    var imagePath: String?
    /// What shows in place of an image that is still loading, or that can't be had.
    private(set) var words: String?
    private(set) var isLoading = false
    /// The room of the pictures above it on the same line.
    var above: CGFloat = 0

    var room: CGFloat { size.height + 2 * Self.gap }

    /// Whether there is more to see than what shows.
    var opensLarger: Bool {
        switch content {
        case .drawing(let drawing): size.width < drawing.width - 1
        case .image, .webImage: image != nil
        case .problem: false
        }
    }

    init?(_ picture: NotePicture, line: NSRange, isBelow: Bool, width: CGFloat, images: NoteImageSource) {
        content = picture.content
        self.line = line
        self.isBelow = isBelow
        switch picture.content {
        case .drawing(let drawing):
            let scale = min(width / drawing.width, Self.maxHeight / drawing.height, 1)
            size = NSSize(width: ceil(drawing.width * scale), height: ceil(drawing.height * scale))
        case .image(let name, _):
            guard let path = images.attached(name), let found = Self.image(at: path) else { return nil }
            size = Self.size(of: found, width: width)
            image = found
            imagePath = path
        case .webImage(let url, _, let wanted):
            switch images.web(url) {
            case .off: return nil
            case .ready(let path):
                if let found = Self.image(at: path) {
                    size = Self.size(of: found, width: min(width, wanted.map { CGFloat($0) } ?? width))
                    image = found
                    imagePath = path
                    return
                }
                words = "This kind of image can’t be shown on this Mac."
            case .loading:
                words = "Loading the image…"
                isLoading = true
            case .failed(let message): words = "The image couldn’t be loaded. \(message)"
            }
            size = Self.size(of: words ?? "", width: width)
            if !isLoading { self.isBelow = true }
        case .problem(let message):
            words = message
            size = Self.size(of: message, width: width)
        }
    }

    private static func size(of image: NSImage, width: CGFloat) -> NSSize {
        let scale = min(width / image.size.width, maxHeight / image.size.height, 1)
        return NSSize(width: ceil(image.size.width * scale), height: ceil(image.size.height * scale))
    }

    private static func size(of words: String, width: CGFloat) -> NSSize {
        let box = problem(words).boundingRect(with: NSSize(width: width, height: 200), options: .usesLineFragmentOrigin)
        return NSSize(width: width, height: ceil(box.height))
    }

    private static let images = NSCache<NSString, NSImage>()

    /// Kept, since the notes are styled at every key press. A stored file never changes.
    private static func image(at path: String) -> NSImage? {
        if let kept = images.object(forKey: path as NSString) { return kept }
        guard let image = NSImage(contentsOfFile: path), image.size.width > 0, image.size.height > 0 else { return nil }
        images.setObject(image, forKey: path as NSString)
        return image
    }

    static func problem(_ message: String) -> NSAttributedString {
        NSAttributedString(string: message, attributes: [
            .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize), .foregroundColor: NSColor.secondaryLabelColor,
        ])
    }

    /// Draws it in a flipped view.
    func draw(in frame: NSRect) {
        if let words {
            Self.problem(words).draw(with: frame, options: .usesLineFragmentOrigin)
            return
        }
        switch content {
        case .drawing(let drawing):
            NotePictureArt.draw(drawing, at: frame.origin, scale: frame.width / drawing.width)
        case .image, .webImage:
            NSGraphicsContext.saveGraphicsState()
            NSBezierPath(roundedRect: frame, xRadius: 6, yRadius: 6).addClip()
            image?.draw(in: frame, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            NSGraphicsContext.restoreGraphicsState()
        case .problem: break
        }
    }
}

/// Draws what the core laid out, in the text color of the view.
enum NotePictureArt {
    static func draw(_ drawing: Drawing, at origin: NSPoint, scale: CGFloat) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.saveGState()
        context.translateBy(x: origin.x, y: origin.y)
        context.scaleBy(x: scale, y: scale)
        // Apart from what is behind it, so words on a line can clear the line under them.
        context.beginTransparencyLayer(auxiliaryInfo: nil)
        for shape in drawing.shapes { draw(shape, in: context) }
        context.endTransparencyLayer()
        context.restoreGState()
    }

    private static func ink(_ alpha: CGFloat) -> NSColor {
        // The label color has some transparency of its own; solid, so every part gets exactly `alpha`.
        let color = NSColor.labelColor.usingColorSpace(.sRGB) ?? .labelColor
        return color.withAlphaComponent(alpha)
    }

    private static func draw(_ shape: DrawnShape, in context: CGContext) {
        switch shape {
        case .box(let x, let y, let width, let height, let radius, let tone):
            let corner = min(radius, width / 2, height / 2)
            fill(NSBezierPath(roundedRect: NSRect(x: x, y: y, width: width, height: height), xRadius: corner, yRadius: corner), tone, in: context)
        case .polygon(let points, let tone):
            guard let first = points.first else { return }
            let path = NSBezierPath()
            path.move(to: NSPoint(x: first.x, y: first.y))
            for point in points.dropFirst() { path.line(to: NSPoint(x: point.x, y: point.y)) }
            path.close()
            fill(path, tone, in: context)
        case .line(let points, let stroke, let start, let end, let isSmooth):
            let points = points.map { NSPoint(x: $0.x, y: $0.y) }
            guard points.count > 1 else { return }
            let path = line(through: points, isSmooth: isSmooth)
            let alpha: CGFloat = switch stroke {
            case .faint: 0.25
            case .thick: 0.75
            case .plain, .dashed: 0.65
            }
            path.lineWidth = switch stroke {
            case .faint: 1
            case .thick: 2.6
            case .plain, .dashed: 1.3
            }
            if stroke == .dashed { path.setLineDash([4, 4], count: 2, phase: 0) }
            ink(alpha).set()
            path.stroke()
            mark(start, from: points[1], at: points[0])
            mark(end, from: points[points.count - 2], at: points[points.count - 1])
        case .text(let x, let y, let text, let size, let isBold, let isDim, let isLeft):
            let words = NSAttributedString(string: text, attributes: [
                .font: NSFont.systemFont(ofSize: size, weight: isBold ? .semibold : .regular),
                .foregroundColor: ink(isDim ? 0.65 : 0.9),
            ])
            let box = words.size()
            words.draw(at: NSPoint(x: isLeft ? x : x - box.width / 2, y: y - box.height / 2))
        }
    }

    private static func fill(_ path: NSBezierPath, _ tone: DrawnTone, in context: CGContext) {
        let border: CGFloat
        switch tone {
        case .page:
            context.setBlendMode(.clear)
            path.fill()
            context.setBlendMode(.normal)
            return
        case .node:
            ink(0.09).setFill()
            border = 0.5
        case .group:
            ink(0.04).setFill()
            border = 0.2
        case .head:
            ink(0.09).setFill()
            border = 0
        case .note:
            NSColor.systemYellow.withAlphaComponent(0.22).setFill()
            border = 0.25
        }
        path.fill()
        guard border > 0 else { return }
        ink(border).setStroke()
        path.lineWidth = 1
        path.stroke()
    }

    /// Straight from point to point, or in one curve that bends at them.
    private static func line(through points: [NSPoint], isSmooth: Bool) -> NSBezierPath {
        let path = NSBezierPath()
        path.move(to: points[0])
        guard isSmooth, points.count > 2 else {
            for point in points.dropFirst() { path.line(to: point) }
            return path
        }
        var from = points[0]
        for index in 1..<(points.count - 1) {
            let bend = points[index], next = points[index + 1]
            let isLast = index == points.count - 2
            let to = isLast ? next : NSPoint(x: (bend.x + next.x) / 2, y: (bend.y + next.y) / 2)
            func near(_ end: NSPoint) -> NSPoint {
                NSPoint(x: end.x + (bend.x - end.x) * 2 / 3, y: end.y + (bend.y - end.y) * 2 / 3)
            }
            path.curve(to: to, controlPoint1: near(from), controlPoint2: near(to))
            from = to
        }
        return path
    }

    private static func mark(_ mark: DrawnMark, from: NSPoint, at: NSPoint) {
        let length = hypot(at.x - from.x, at.y - from.y)
        guard mark != .none, length >= 0.5 else { return }
        let dx = (at.x - from.x) / length, dy = (at.y - from.y) / length
        func step(_ back: CGFloat, _ side: CGFloat) -> NSPoint {
            NSPoint(x: at.x - dx * back - dy * side, y: at.y - dy * back + dx * side)
        }
        let path = NSBezierPath()
        switch mark {
        case .none:
            return
        case .arrow:
            path.move(to: at)
            path.line(to: step(8, 4))
            path.line(to: step(8, -4))
            path.close()
            path.fill()
        case .circle:
            let center = step(4, 0)
            path.appendOval(in: NSRect(x: center.x - 3.5, y: center.y - 3.5, width: 7, height: 7))
            path.fill()
        case .cross:
            for side: CGFloat in [4, -4] {
                path.move(to: step(9, side))
                path.line(to: step(1, -side))
            }
            path.lineWidth = 1.3
            path.stroke()
        }
    }
}

/// A diagram on its own, larger, in the popover its button opens.
final class LargeDrawingView: NSView {
    private static let scale: CGFloat = 1.4
    private static let margin: CGFloat = 20
    private let drawing: Drawing

    init(_ drawing: Drawing) {
        self.drawing = drawing
        super.init(frame: NSRect(
            x: 0, y: 0, width: ceil(drawing.width * Self.scale) + 2 * Self.margin, height: ceil(drawing.height * Self.scale) + 2 * Self.margin))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a nib") }

    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        NotePictureArt.draw(drawing, at: NSPoint(x: Self.margin, y: Self.margin), scale: Self.scale)
    }

    /// A popover and not a sheet: notes are also edited in a sheet, which another one would close.
    static func open(_ drawing: Drawing, from button: NSRect, of view: NSView) {
        let large = LargeDrawingView(drawing)
        let scroll = NSScrollView()
        scroll.documentView = large
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true
        scroll.autohidesScrollers = true
        let controller = NSViewController()
        controller.view = scroll
        let popover = NSPopover()
        popover.behavior = .transient
        popover.appearance = view.effectiveAppearance
        popover.contentViewController = controller
        popover.contentSize = NSSize(width: min(large.frame.width, 960), height: min(large.frame.height, 640))
        popover.show(relativeTo: button, of: view, preferredEdge: .minY)
    }
}

extension NoteSnippet {
    static let all: [NoteSnippet] = [.codeBlock, .flowchart, .sequence, .table, .checklist, .bulletList, .heading, .quote]

    var title: String {
        switch self {
        case .codeBlock: "Code Block"
        case .flowchart: "Flowchart"
        case .sequence: "Sequence Diagram"
        case .table: "Table"
        case .checklist: "Checklist"
        case .bulletList: "List"
        case .heading: "Heading"
        case .quote: "Quote"
        }
    }

    var symbol: String {
        switch self {
        case .codeBlock: "chevron.left.forwardslash.chevron.right"
        case .flowchart: "arrow.triangle.branch"
        case .sequence: "arrow.left.arrow.right"
        case .table: "tablecells"
        case .checklist: "checklist"
        case .bulletList: "list.bullet"
        case .heading: "textformat.size"
        case .quote: "text.quote"
        }
    }

    /// Pressed with ⌃⌥⌘.
    var key: KeyEquivalent {
        switch self {
        case .codeBlock: "c"
        case .flowchart: "f"
        case .sequence: "q"
        case .table: "t"
        case .checklist: "x"
        case .bulletList: "l"
        case .heading: "h"
        case .quote: "u"
        }
    }
}

/// Lets a button beside the editor reach it.
final class MarkdownHandle {
    weak var view: MarkdownTextView?
}

/// Puts code, diagrams, tables, and more into the notes beside it.
struct InsertMenu: View {
    let editor: MarkdownHandle
    /// There has to be an item to attach them to.
    var takesImages = true

    var body: some View {
        Menu {
            ForEach(NoteSnippet.all, id: \.self) { snippet in
                Button { editor.view?.insert(snippet) } label: { Label(snippet.title, systemImage: snippet.symbol) }
            }
            if takesImages {
                Divider()
                Button { editor.view?.chooseImage() } label: { Label("Image…", systemImage: "photo") }
            }
        } label: {
            Label("Insert", systemImage: "plus")
        }
        .glassMenu()
        .controlSize(.small)
        .fixedSize()
        .help("Insert code, a diagram, a table, and more")
    }
}

/// The same in the menu bar, for the notes being edited.
struct InsertCommands: View {
    var body: some View {
        Menu("Insert in Notes") {
            ForEach(NoteSnippet.all, id: \.self) { snippet in
                Button(snippet.title) {
                    if let view = NSApp.keyWindow?.firstResponder as? MarkdownTextView, view.isEditable {
                        view.insert(snippet)
                    } else {
                        NSSound.beep()
                    }
                }
                .keyboardShortcut(snippet.key, modifiers: [.command, .option, .control])
            }
        }
    }
}

/// Says that finishing an item lets another one start.
struct ReadyBar: View {
    let model: AppModel

    var body: some View {
        // One bar at a time: the parent to finish comes first.
        if model.partsDone == nil, let first = model.readyTasks.first {
            HStack(spacing: 14) {
                Image(systemName: "flag.checkered").foregroundStyle(.tint)
                Text(model.readyTasks.count == 1
                    ? "\(model.identifier(of: first)) is ready to start"
                    : "\(model.identifier(of: first)) and \(model.readyTasks.count - 1) more are ready to start")
                    .help(first.title)
                Button("Open") {
                    model.readyTasks = []
                    model.open(first)
                }
                .buttonStyle(.plain)
                .fontWeight(.semibold)
                .foregroundStyle(.tint)
            }
            .font(.system(size: 13.5))
            .padding(.horizontal, 18)
            .frame(height: 42)
            .liquidGlass(in: Capsule())
            .shadow(color: .black.opacity(0.18), radius: 14, y: 5)
            // Above Home's bar to undo what was just finished.
            .padding(.bottom, model.destination == .home ? 76 : 24)
            .transition(.move(edge: .bottom).combined(with: .opacity))
            .task(id: model.readyTasks.map(\.id)) {
                do { try await Task.sleep(for: .seconds(8)) } catch { return }
                model.readyTasks = []
            }
        }
    }
}

/// The switch in Settings for images on the web.
struct WebImageSettings: View {
    let model: AppModel
    @ViewState private var isOn = true

    var body: some View {
        Toggle(isOn: Binding(get: { isOn }, set: { isOn = $0; model.loadsWebImages = $0 })) {
            Text(SettingEntry.webImages.title)
            Text("Mugen loads them from the sites they are on, which can see your internet address, and keeps them on this Mac. GitHub is sent your sign-in only for images it refuses without it.")
        }
        .settingAnchor(.webImages)
        .onAppear { isOn = model.loadsWebImages }
    }
}
