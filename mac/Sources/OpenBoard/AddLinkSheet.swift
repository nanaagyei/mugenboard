import OpenBoardCore
import SwiftUI

struct LinkCandidate: Identifiable, Equatable {
    let task: TaskItem
    let identifier: String
    let projectName: String

    var id: String { task.id }

    func matches(_ words: [Substring]) -> Bool {
        guard !words.isEmpty else { return true }
        let haystack = "\(identifier) \(task.title) \(projectName)".lowercased()
        return words.allSatisfy { haystack.contains($0) }
    }
}

/// Modal sheet to link a work item to another open item (`blocks`, blocked by, or `relates`), make it a part of one,
/// or add external `evidence`.
struct AddLinkSheet: View {
    /// What the item is to the other one. "Blocked by" is the same link as "blocks", from the other side.
    private enum Relation {
        case blocks, blockedBy, relates, partOf, evidence
    }

    let model: AppModel
    let task: TaskItem

    @ViewState private var relation: Relation = .blocks
    @ViewState private var candidates: [LinkCandidate] = []
    /// The item and what is below it, which can't be its parent.
    @ViewState private var family: Set<String> = []
    @ViewState private var query = ""
    @ViewState private var targetTaskID: String = ""
    @ViewState private var reference = ""
    @Environment(\.dismiss) private var dismiss

    private var available: [LinkCandidate] {
        guard relation == .partOf else { return candidates }
        return candidates.filter {
            $0.task.projectId == task.projectId && $0.id != task.parentId && !family.contains($0.id)
        }
    }

    private var filteredCandidates: [LinkCandidate] {
        let words = query.lowercased().split(whereSeparator: \.isWhitespace)
        return available.filter { $0.matches(words) }
    }

    private var canAdd: Bool {
        if relation == .evidence {
            return !reference.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
        return !targetTaskID.isEmpty && filteredCandidates.contains(where: { $0.id == targetTaskID })
    }

    var body: some View {
        let items = filteredCandidates
        VStack(alignment: .leading, spacing: 14) {
            Text("Add Link to \(model.identifier(of: task))")
                .font(.headline)

            Picker("Kind", selection: $relation) {
                Text("Blocks (this item blocks another)").tag(Relation.blocks)
                Text("Blocked by (this item waits for another)").tag(Relation.blockedBy)
                Text("Relates to (another work item)").tag(Relation.relates)
                Text("Part of (this item is a subtask of another)").tag(Relation.partOf)
                Text("Evidence (URL or file path)").tag(Relation.evidence)
            }
            .labelsHidden()
            .frame(maxWidth: .infinity, alignment: .leading)

            if relation == .evidence {
                TextField("https://… or /path/to/file", text: $reference)
                    .textFieldStyle(.roundedBorder)
                    .onSubmit(submit)
            } else if available.isEmpty {
                Text("No open work items available to link.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        Image(systemName: "magnifyingglass")
                            .foregroundStyle(.secondary)
                        TextField("Search open work items…", text: $query)
                            .textFieldStyle(.plain)
                            .onSubmit(submit)
                        if !query.isEmpty {
                            Button {
                                query = ""
                            } label: {
                                Image(systemName: "xmark.circle.fill")
                                    .foregroundStyle(.tertiary)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Clear search")
                        }
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(.quaternary.opacity(0.45)))

                    if items.isEmpty {
                        Text("No matches for “\(query)”.")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, minHeight: 180)
                    } else {
                        ScrollView {
                            LazyVStack(spacing: 2) {
                                ForEach(items) { candidate in
                                    let selected = candidate.id == targetTaskID
                                    Button {
                                        targetTaskID = candidate.id
                                    } label: {
                                        HStack(spacing: 8) {
                                            StatusIcon(status: candidate.task.status)
                                            Text(candidate.identifier)
                                                .font(.system(size: 12, weight: .medium).monospacedDigit())
                                                .foregroundStyle(.secondary)
                                            Text(candidate.task.title)
                                                .lineLimit(1)
                                                .truncationMode(.tail)
                                            Spacer(minLength: 6)
                                            if candidate.task.projectId != task.projectId {
                                                Text(candidate.projectName)
                                                    .font(.caption)
                                                    .foregroundStyle(.secondary)
                                                    .lineLimit(1)
                                            }
                                            if selected {
                                                Image(systemName: "checkmark")
                                                    .font(.system(size: 11, weight: .semibold))
                                                    .foregroundStyle(Color.accentColor)
                                            }
                                        }
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 6)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .background(
                                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                                .fill(selected ? Color.accentColor.opacity(0.16) : Color.clear)
                                        )
                                        .contentShape(Rectangle())
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                            .padding(4)
                        }
                        .frame(height: 180)
                        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(.quaternary.opacity(0.28)))
                        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(.separator.opacity(0.6)))
                    }
                }
            }

            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                    .glassButton()
                Button("Add", action: submit)
                    .keyboardShortcut(.defaultAction)
                    .glassButton(prominent: true)
                    .disabled(!canAdd)
            }
        }
        .padding(20)
        .frame(width: 440)
        .alert("Something Went Wrong", isPresented: isPresent(model, \.errorMessage), presenting: model.errorMessage) { _ in
            Button("OK") {}
        } message: { message in
            Text(message)
        }
        .onAppear {
            if candidates.isEmpty {
                candidates = model.openLinkCandidates(excluding: task.id)
            }
            family = model.family(of: task)
            if model.isChoosingParent { relation = .partOf }
            pickTarget()
        }
        .onChange(of: query) { pickTarget() }
        .onChange(of: relation) { pickTarget() }
    }

    /// Keeps the picked item while it's in the list, and takes the first one otherwise.
    private func pickTarget() {
        let matches = filteredCandidates
        if !matches.contains(where: { $0.id == targetTaskID }) {
            targetTaskID = matches.first?.id ?? ""
        }
    }

    private func submit() {
        guard canAdd else { return }
        let ok = if relation == .evidence {
            model.createItemLink(
                sourceItemID: task.id,
                kind: .evidence,
                targetItemID: nil,
                targetRef: reference.trimmingCharacters(in: .whitespacesAndNewlines)
            )
        } else if relation == .partOf {
            model.setParent(of: task, to: targetTaskID)
        } else {
            model.createItemLink(
                sourceItemID: relation == .blockedBy ? targetTaskID : task.id,
                kind: relation == .relates ? .relates : .blocks,
                targetItemID: relation == .blockedBy ? task.id : targetTaskID,
                targetRef: nil
            )
        }
        if ok { dismiss() }
    }
}
