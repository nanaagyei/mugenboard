import AppKit
import OpenBoardCore
import SwiftUI

/// Shows Quick Add in a panel of its own while `AppModel.quickAdd` is set. The panel takes the keyboard
/// without making Mugen the app in front, so the app from before never leaves, and Mugen's window stays
/// where it is.
final class QuickAddHost: NSObject, NSWindowDelegate {
    private weak var model: AppModel?
    private(set) var panel: QuickAddPanel?

    init(model: AppModel) {
        self.model = model
        super.init()
        GlobalShortcut.onPress { [weak model] in model?.beginQuickAdd(fromAnyApp: true) }
        model.useQuickAddShortcut()
    }

    func show(_ quick: QuickAdd?) {
        panel?.delegate = nil
        // Not closed: Mugen quits when its last window closes, and its own may be minimized.
        panel?.orderOut(nil)
        panel = nil
        guard let quick, let model else { return }
        let panel = QuickAddPanel(model: model, quick: quick)
        panel.delegate = self
        self.panel = panel
        comeForward()
    }

    func comeForward() {
        panel?.orderFrontRegardless()
        panel?.makeKey()
    }

    func windowDidResignKey(_ notification: Notification) {
        // Nothing typed, nothing lost: it doesn't stay on top of what the person went on to.
        Task { [weak self] in
            guard let self, let panel = self.panel, !panel.isKeyWindow, panel.quick.line.isEmpty else { return }
            self.model?.quickAdd = nil
        }
    }
}

final class QuickAddPanel: NSPanel {
    static let width: CGFloat = 560
    let quick: QuickAdd
    private weak var model: AppModel?

    init(model: AppModel, quick: QuickAdd) {
        self.quick = quick
        self.model = model
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: Self.width, height: 100), styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered, defer: false
        )
        title = "Quick Add"
        isReleasedWhenClosed = false
        isRestorable = false
        level = .floating
        collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary, .transient]
        // It opens while Mugen is hidden or behind another app, too.
        canHide = false
        hidesOnDeactivate = false
        isMovableByWindowBackground = true
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        let content = NSHostingView(
            rootView: QuickAddView(model: model, quick: quick) { [weak self] in self?.fit($0) }
                .modifier(Themed())
                .defaultAppStorage(Launch.defaults)
        )
        // The panel follows the content's height by itself, and keeps its top edge where it is.
        content.sizingOptions = []
        contentView = content
        place()
    }

    /// A panel without a title bar doesn't take the keyboard unless it says so.
    override var canBecomeKey: Bool { true }

    override func cancelOperation(_ sender: Any?) { model?.quickAdd = nil }

    /// In the upper part of the screen the person is looking at.
    private func place() {
        guard let area = (NSScreen.main ?? NSScreen.screens.first)?.visibleFrame else { return }
        setFrameTopLeftPoint(NSPoint(x: area.midX - frame.width / 2, y: area.maxY - area.height / 4))
    }

    private func fit(_ height: CGFloat) {
        let height = height.rounded(.up)
        guard height > 0, height != frame.height else { return }
        setFrame(NSRect(x: frame.minX, y: frame.maxY - height, width: frame.width, height: height), display: true)
        invalidateShadow()
    }
}

struct QuickAddView: View {
    let model: AppModel
    let quick: QuickAdd
    /// Told how tall the content is.
    let fit: (CGFloat) -> Void
    @ViewState private var focusRequest = 0

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        VStack(alignment: .leading, spacing: 10) {
            PlainTextField(
                placeholder: "Fix header #WEB !high tomorrow *Bug", text: Binding(get: { quick.line }, set: { quick.read($0) }),
                font: .preferredFont(forTextStyle: .title3), focusesOnAppear: true, placesCaretAtEnd: true,
                focusRequest: focusRequest, onSubmit: { model.addQuickItem() }, onCancel: { model.quickAdd = nil }
            )
            .accessibilityLabel("Quick Add")
            if !quick.chips.isEmpty {
                FlowLayout(spacing: 6) {
                    ForEach(quick.chips) { chip($0) }
                }
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(quick.hint)
                    .foregroundStyle(quick.problem == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(.red))
                    .accessibilityAddTraits(.updatesFrequently)
                if let unrecognized = quick.unrecognized {
                    Text(unrecognized).foregroundStyle(.secondary)
                }
            }
            .font(.callout)
        }
        .padding(16)
        .frame(width: QuickAddPanel.width, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
        // Opaque: it lies over any app, whose text would show through.
        .background(Color(nsColor: .windowBackgroundColor), in: shape)
        .overlay(shape.strokeBorder(.separator))
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height in
            // Not while SwiftUI still lays the panel out.
            Task { fit(height) }
        }
        .frame(maxHeight: .infinity, alignment: .top)
    }

    private func chip(_ piece: QuickPiece) -> some View {
        Button {
            quick.keep(piece)
            focusRequest += 1
        } label: {
            HStack(spacing: 5) {
                Text(piece.label)
                Image(systemName: "xmark").font(.caption2).foregroundStyle(.secondary)
            }
        }
        .glassButton()
        .controlSize(.small)
        .help("Keep this word in the title")
        .accessibilityLabel("\(piece.label). Keep “\(quick.word(piece))” in the title")
    }
}

/// The shortcut from any app, in Settings.
struct QuickAddShortcutSettings: View {
    let model: AppModel
    @AppStorage(SettingKey.quickAddShortcut) private var shortcut: QuickAddShortcut = .off

    var body: some View {
        Picker(selection: $shortcut) {
            ForEach(QuickAddShortcut.allCases) { Text($0.title).tag($0) }
        } label: {
            Text(SettingEntry.quickAddShortcut.title)
            Text("Opens a line for a new work item over whatever is in front, while Mugen is open, also without its window. Other apps don’t get these keys then.")
        }
        .settingAnchor(.quickAddShortcut)
        .onAppear { model.useQuickAddShortcut() }
        .onChange(of: shortcut) { model.useQuickAddShortcut() }
        if model.quickAddShortcut.isTaken {
            Label("macOS or another app already uses \(shortcut.title). Choose another one.", systemImage: "exclamationmark.triangle")
                .foregroundStyle(.orange)
        }
    }
}
