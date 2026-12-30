import OpenBoardCore
import SwiftUI

extension AgentUsage {
    /// How far the limits are used up, or that there are none.
    var limitsText: String {
        let set = [tokenWords, hourWords].filter { !$0.isEmpty }
        return set.isEmpty ? "No weekly limits" : set.joined(separator: " · ")
    }

    /// Nothing was used, and nothing is limited.
    var isEmpty: Bool { byProject.isEmpty && limits.tokens == nil && limits.hours == nil }
}

extension AppModel {
    /// Asked once a minute. The core tells each limit once, so ask only when there is someone to show it.
    func tellUsage() {
        guard let notices else { return }
        let words = attempt { try store.agentUsageToTell() } ?? []
        if !words.isEmpty { notices.show(usage: words) }
    }
}

/// What agents and planning helpers used this week, on the Agents page. The core counts, and has the
/// words for it.
struct UsageCard: View {
    let model: AppModel
    let usage: AgentUsage

    var body: some View {
        Card(title: "This Week", symbol: "gauge.with.dots.needle.33percent") {
            HStack {
                Text(verbatim: usage.limitsText).font(.callout.weight(.semibold))
                Spacer()
                Button("Weekly Limits…") { model.isSettingUsageLimits = true }
                    .glassButton()
                    .controlSize(.small)
                    .help("Weekly Limits… (⇧⌘L)")
            }
            if usage.byProject.isEmpty {
                Text("Nothing used since Monday.").foregroundStyle(.secondary)
            } else {
                HStack(alignment: .top, spacing: 24) {
                    lines("By project", usage.byProject)
                    lines("By agent and model", usage.bySource)
                }
                if !usage.note.isEmpty {
                    Text(verbatim: usage.note).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
    }

    private func lines(_ title: String, _ lines: [UsageLine]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.caption).foregroundStyle(.secondary)
            ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                VStack(alignment: .leading, spacing: 1) {
                    Text(verbatim: line.name).font(.callout.weight(.medium)).lineLimit(1).truncationMode(.middle).help(line.name)
                    Text(verbatim: line.words).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A typed limit: a whole number, with or without `,` or spaces in it. Nothing is no limit.
struct TypedLimit {
    let number: Int64?
    let isReadable: Bool

    init(_ text: String) {
        let digits = text.filter { !$0.isWhitespace && $0 != "," }
        number = Int64(digits)
        isReadable = digits.isEmpty || number != nil
    }
}

/// The fields hold text: one bound to a number only has it once typing ended, which Return on Save doesn't do.
struct UsageLimitsSheet: View {
    let model: AppModel
    @ViewState private var tokens = ""
    @ViewState private var hours = ""
    @ViewState private var problem: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Weekly Limits").font(.headline)
            number("Tokens for planning helpers", $tokens)
            number("Hours for the agents’ queue", $hours)
            Text("Mugen tells you at 80%. At 100% it sends nothing more to a provider with a key, and pauses the queue. Agents at work go on. A week begins on Monday.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if let problem { Text(verbatim: problem).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Save", action: save)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 420)
        .onAppear {
            do {
                let limits = try model.store.agentUsage(day: nil).limits
                tokens = limits.tokens.map { String($0) } ?? ""
                hours = limits.hours.map { String($0) } ?? ""
            } catch {
                problem = error.userMessage
            }
        }
    }

    private func number(_ title: String, _ text: Binding<String>) -> some View {
        LabeledContent(title) {
            TextField(title, text: text, prompt: Text("No limit"))
                .labelsHidden()
                .textFieldStyle(.roundedBorder)
                .multilineTextAlignment(.trailing)
                .frame(width: 130)
        }
    }

    /// A number that is out of range is refused by the core, in words.
    private func save() {
        let (tokens, hours) = (TypedLimit(tokens), TypedLimit(hours))
        guard tokens.isReadable, hours.isReadable else {
            problem = "Type a whole number, or leave the field empty for no limit."
            return
        }
        do {
            try model.store.setAgentUsageLimits(limits: UsageLimits(tokens: tokens.number, hours: hours.number))
        } catch {
            problem = error.userMessage
            return
        }
        model.agents.reloadUsage()
        dismiss()
    }
}
