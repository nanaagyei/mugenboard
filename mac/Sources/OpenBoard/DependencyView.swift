import AppKit
import OpenBoardCore
import SwiftUI

struct DependencyView: View {
    let model: AppModel
    let project: Project
    @ViewState private var frame: CanvasFrame?
    @ViewState private var dragging = false
    @ViewState private var size = CGSize.zero
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Button("−") { send("out") }.glassButton()
                Button("+") { send("in") }.glassButton()
                Button("Tidy Up") { send("tidy") }.glassButton()
                Button("Copy as Mermaid") { send("copy") }.glassButton()
                Menu("Links") {
                    Button("Start blocking link") { send("link") }
                    Button("Connect to selection") { send("connect") }
                    Button("Cancel link") { send("cancel") }
                    ForEach(Array((frame?.removals ?? []).enumerated()), id: \.offset) { i, title in
                        Button("Remove \(title)") { send("remove-\(i)") }
                    }
                }.glassMenu()
                Button("Open") { send("open") }.glassButton()
            }
            Text(frame?.message ?? "").font(.headline)
            Text("Drag a dot to link · Arrows select · Shift + arrows move · Bold lines show the longest open chain")
                .font(.caption).foregroundStyle(.secondary)
            GeometryReader { proxy in
                Canvas { context, _ in
                    if let frame { Self.draw(frame, in: &context) }
                }
                .contentShape(Rectangle())
                .focusable()
                .focused($focused)
                .onAppear { size = proxy.size; send("load") }
                .onChange(of: proxy.size) { size = proxy.size; send("frame") }
                .onChange(of: model.tasks) { send("load") }
                .gesture(DragGesture(minimumDistance: 0).onChanged { drag in
                    if !dragging { dragging = true; send("press", drag.startLocation) }
                    send("drag", drag.location)
                }.onEnded { drag in
                    dragging = false
                    send("release", drag.location)
                })
                .onKeyPress { key in
                    let shift = key.modifiers.contains(.shift)
                    switch key.key {
                    case .leftArrow: send(shift ? "move-left" : "previous")
                    case .rightArrow: send(shift ? "move-right" : "next")
                    case .upArrow: send(shift ? "move-up" : "previous")
                    case .downArrow: send(shift ? "move-down" : "next")
                    case .return: send("open")
                    case .escape: send("cancel")
                    default: return .ignored
                    }
                    return .handled
                }
            }.clipped()
        }.padding()
    }

    private func send(_ action: String, _ point: CGPoint = .zero) {
        guard let next = model.attempt({
            try model.store.dependencies(projectId: project.id, action: action, x: point.x, y: point.y,
                                         width: size.width, height: size.height)
        }) else { return }
        frame = next
        if action == "open", !next.selectedId.isEmpty {
            model.selectedTaskID = next.selectedId
        } else if action == "copy" {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(next.text, forType: .string)
        } else if action != "frame" { focused = true }
        if action == "release" || action == "connect" || action.hasPrefix("remove-") { model.reloadTasks() }
    }

    private static func draw(_ frame: CanvasFrame, in context: inout GraphicsContext) {
        for line in frame.lines {
            var path = Path()
            let end = CGPoint(x: line.endX, y: line.endY)
            path.move(to: CGPoint(x: line.x, y: line.y))
            path.addLine(to: end)
            if line.directed {
                let angle = atan2(line.endY - line.y, line.endX - line.x)
                for a in [angle - 0.5, angle + 0.5] {
                    path.move(to: end)
                    path.addLine(to: CGPoint(x: end.x - cos(a) * 10, y: end.y - sin(a) * 10))
                }
            }
            context.stroke(path, with: .color(line.highlighted ? .accentColor : .secondary), lineWidth: line.highlighted ? 4 : 1.5)
        }
        for node in frame.boxes {
            var card = context
            card.translateBy(x: node.x, y: node.y)
            card.scaleBy(x: frame.zoom, y: frame.zoom)
            card.opacity = node.dim ? 0.6 : 1
            let border = Path(roundedRect: CGRect(x: 0, y: 0, width: 196, height: 68), cornerRadius: 9)
            card.fill(border, with: .color(Color(nsColor: .controlBackgroundColor)))
            card.stroke(border, with: .color(node.selected || node.highlighted ? .accentColor : .secondary),
                        lineWidth: node.selected ? 3 : 1)
            card.fill(Path(ellipseIn: CGRect(x: 179, y: 28, width: 12, height: 12)), with: .color(.accentColor))
            card.clip(to: Path(CGRect(x: 10, y: 4, width: 162, height: 60)))
            card.draw(Text(node.caption).font(.caption), at: CGPoint(x: 11, y: 18), anchor: .leading)
            card.draw(Text(node.title).font(.headline), at: CGPoint(x: 11, y: 44), anchor: .leading)
        }
    }
}
