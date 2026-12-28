import OpenBoardCore
import SwiftUI

/// On an item that changed since the person here last looked, with what changed as its tooltip.
struct NewsDot: View {
    var told: String?

    var body: some View {
        Circle()
            .fill(Color.accentColor)
            .frame(width: 7, height: 7)
            .padding(3)
            .contentShape(Rectangle())
            .help(told ?? "")
            .accessibilityElement()
            .accessibilityLabel(told ?? "New")
            .accessibilityHidden(told == nil)
    }
}

/// The line above a shared project's page that says what the others did.
struct NewsBanner: View {
    let model: AppModel
    let project: Project

    var body: some View {
        let summary = model.news.news.summary
        if !summary.isEmpty && model.projectTab != .activity {
            VStack(spacing: 0) {
                HStack(spacing: 8) {
                    NewsDot()
                    Text(verbatim: summary)
                        .lineLimit(1)
                        .help(summary)
                    Spacer(minLength: 8)
                    Button("See What Changed") { model.showActivity(of: project) }
                        .glassButton()
                    Button { model.markNewsRead() } label: { Image(systemName: "xmark") }
                        .glassButton(circle: true)
                        .help("Mark as read (⌥⌘U)")
                        .accessibilityLabel("Mark as read")
                }
                .controlSize(.small)
                .padding(.horizontal, 20)
                .padding(.vertical, 7)
                .background(Color.accentColor.opacity(0.1))
                Divider()
            }
        }
    }
}

/// Whose changes the Activity page shows.
struct ActivityPersonMenu: View {
    let model: AppModel
    let project: Project

    var body: some View {
        let people = model.people.filter { $0.projectId == project.id }
        let chosen = people.first { $0.id == model.news.person }?.name ?? "Everyone"
        Menu {
            Picker("Changes by", selection: Binding(get: { model.news.person }, set: { model.showActivity(by: $0) })) {
                Text("Everyone").tag(String?.none)
                ForEach(people, id: \.id) { member in
                    Text(member.state == .removed ? "\(member.name) (left)" : member.name).tag(String?.some(member.id))
                }
            }
            .pickerStyle(.inline)
        } label: {
            Label(chosen, systemImage: "person")
        }
        .glassMenu()
        .help("Whose changes to show")
        .accessibilityLabel("Changes by \(chosen)")
    }
}

/// What is new first, then everything by day.
struct ActivityPage: View {
    /// The list of what is new ends with how many more there are.
    private static let mostNew = 12
    let model: AppModel

    var body: some View {
        let news = model.news.news
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 20) {
                if !news.entries.isEmpty && model.news.person == nil { fresh(news) }
                if model.news.activity.isEmpty { Text("Nothing here yet").foregroundStyle(.secondary) }
                ForEach(ActivityDay.days(of: model.news.activity)) { day in
                    VStack(alignment: .leading, spacing: 0) {
                        Text(verbatim: day.title).font(.headline).padding(.bottom, 6)
                        ForEach(Array(day.entries.enumerated()), id: \.offset) { _, entry in
                            Divider()
                            ActivityRow(model: model, entry: entry, when: entry.date.formatted(date: .omitted, time: .shortened))
                        }
                    }
                }
                if model.news.hasEarlier {
                    Button("Show Earlier") { model.showEarlierActivity() }
                        .glassButton()
                        .frame(maxWidth: .infinity)
                }
            }
            .padding(20)
        }
    }

    private func fresh(_ news: News) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                NewsDot()
                Text("Since you last looked").font(.headline)
                Spacer(minLength: 8)
                Button("Mark as Read") { model.markNewsRead() }
                    .glassButton()
                    .controlSize(.small)
                    .help("Mark as read (⌥⌘U)")
            }
            Text(verbatim: news.summary).padding(.vertical, 6)
            ForEach(Array(news.entries.prefix(Self.mostNew).enumerated()), id: \.offset) { _, entry in
                Divider()
                ActivityRow(model: model, entry: entry, when: entry.date.formatted(date: .abbreviated, time: .shortened))
            }
            if news.entries.count > Self.mostNew {
                Text("and \(news.entries.count - Self.mostNew) more below").font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(16)
        .liquidGlass(in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

private struct ActivityRow: View {
    let model: AppModel
    let entry: NewsEntry
    let when: String
    @ViewState private var isHovered = false

    var body: some View {
        if entry.isHere {
            row
                .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Color.primary.opacity(isHovered ? 0.06 : 0)))
                .onHover { isHovered = $0 }
                .onTapGesture { model.open(entry) }
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isButton)
                .accessibilityAction(.default) { model.open(entry) }
        } else {
            row.accessibilityElement(children: .combine)
        }
    }

    private var row: some View {
        HStack(spacing: 10) {
            if let member = model.people.first(where: { $0.id == entry.memberId }) {
                PersonPicture(member, size: 24)
            } else {
                Image(systemName: "person").foregroundStyle(.secondary).frame(width: 24, height: 24)
            }
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 6) {
                    if !entry.name.isEmpty {
                        Text(verbatim: entry.name)
                            .font(.system(size: 11, weight: .medium).monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                    Text(verbatim: entry.displayTitle).fontWeight(.medium).lineLimit(1)
                }
                Text(verbatim: entry.line)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .help(entry.line)
            }
            Spacer(minLength: 8)
            Text(verbatim: when).font(.caption).foregroundStyle(.secondary).fixedSize()
        }
        .padding(.vertical, 6)
        .padding(.horizontal, 4)
        .contentShape(Rectangle())
    }
}
