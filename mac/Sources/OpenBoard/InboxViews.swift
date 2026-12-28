import OpenBoardCore
import SwiftUI

/// What others did that is for the person here: mentions, comments, answers, and items assigned to them.
struct InboxPage: View {
    let model: AppModel

    var body: some View {
        let inbox = model.inbox.inbox
        if inbox.entries.isEmpty {
            ContentUnavailableView(
                "Nothing Here Yet", systemImage: "tray",
                description: Text("When someone writes @ and your name, comments on an item of yours, or assigns one to you, it shows here."))
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Inbox").font(.largeTitle.weight(.semibold))
                            Text("Mentions, answers, and items assigned to you. Nobody sees what you read.").foregroundStyle(.secondary)
                        }
                        Spacer(minLength: 8)
                        if inbox.unread > 0 {
                            Button("Mark All as Read") { model.markInboxRead() }
                                .glassButton()
                        }
                    }
                    LazyVStack(spacing: 0) {
                        ForEach(inbox.entries, id: \.id) { entry in
                            InboxRow(model: model, entry: entry)
                            if entry.id != inbox.entries.last?.id { Divider() }
                        }
                    }
                    .padding(8)
                    .liquidGlass(in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                }
                .padding(28)
                .frame(maxWidth: 1100, alignment: .leading)
            }
        }
    }
}

private struct InboxRow: View {
    let model: AppModel
    let entry: InboxEntry
    @ViewState private var isHovered = false

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            // Always there, so the names stand below each other.
            NewsDot(told: entry.unread ? "Unread" : nil)
                .opacity(entry.unread ? 1 : 0)
                .padding(.top, 8)
            if let member = model.people.first(where: { $0.id == entry.memberId }) {
                PersonPicture(member, size: 28)
            } else {
                Image(systemName: "person").foregroundStyle(.secondary).frame(width: 28, height: 28)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: entry.line).fontWeight(entry.unread ? .semibold : .regular)
                if !entry.short.isEmpty { Text(verbatim: entry.short).lineLimit(3) }
                Text(verbatim: place).font(.callout).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 8)
            Text(entry.date, format: .dateTime.day().month().hour().minute())
                .font(.caption).foregroundStyle(.secondary).fixedSize().padding(.top, 2)
        }
        .padding(.vertical, 8)
        .padding(.horizontal, 6)
        .contentShape(Rectangle())
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Color.primary.opacity(isHovered ? 0.06 : 0)))
        .onHover { isHovered = $0 }
        .onTapGesture { model.open(entry) }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityAction(.default) { model.open(entry) }
    }

    private var place: String {
        model.project(withID: entry.projectId).map { "\(entry.about) · \($0.name)" } ?? entry.about
    }
}

/// Beside Home, once someone else can write: the Inbox, and how much in it is unread.
struct InboxButton: View {
    let model: AppModel

    var body: some View {
        let unread = Int(model.inbox.inbox.unread)
        let isSelected = model.destination == .inbox
        if model.hasInbox || isSelected {
            Button {
                model.destination = .inbox
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: isSelected ? "tray.fill" : "tray")
                    if unread > 0 { Text("\(unread)").font(.caption.weight(.semibold)).monospacedDigit() }
                }
            }
            .glassButton(circle: unread == 0)
            .controlSize(.small)
            .focusEffectDisabled()
            .focusable(false)
            .help(unread > 0 ? "Inbox: \(unread) unread (⌥⌘N)" : "Inbox (⌥⌘N)")
            .accessibilityLabel(unread > 0 ? "Inbox, \(unread) unread" : "Inbox")
            .accessibilityAddTraits(isSelected ? .isSelected : [])
        }
    }
}
