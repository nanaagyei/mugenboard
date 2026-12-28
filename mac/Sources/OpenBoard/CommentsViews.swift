import AppKit
import OpenBoardCore
import SwiftUI

/// The comments below a work item, and the field to write one, where "@" lists the people of the project.
struct TaskCommentsSection: View {
    static let anchor = "TaskComments"
    let model: AppModel
    let task: TaskItem
    @ViewState private var editor = MarkdownHandle()
    @ViewState private var choices = MentionChoices(typed: "", people: [])
    @ViewState private var chosen = 0

    private var draft: CommentDraft { model.inbox.drafts[task.id] ?? CommentDraft() }

    var body: some View {
        let comments = model.comments(on: task.id)
        GlassGroup {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 6) {
                    Text("Comments").font(.subheadline.weight(.semibold))
                    if !comments.isEmpty { Text("\(comments.count)").font(.caption).foregroundStyle(.secondary) }
                }
                ForEach(comments, id: \.id) { comment in
                    CommentRow(model: model, comment: comment) { edit(comment) } delete: { model.commentPendingDeletion = comment }
                }
                if !choices.people.isEmpty { people }
                composer
            }
            .padding(12)
        }
        .onChange(of: task.id) { choices = MentionChoices(typed: "", people: []) }
    }

    private var composer: some View {
        VStack(alignment: .trailing, spacing: 8) {
            MarkdownEditor(
                text: Binding(get: { draft.text }, set: { typed($0) }),
                placeholder: "Write a comment, @ to mention someone",
                minHeight: 40,
                maxHeight: 200,
                onFocusChange: { isFocused in if !isFocused { choices = MentionChoices(typed: "", people: []) } },
                handle: editor,
                onKey: press
            )
            .padding(8)
            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Color.primary.opacity(0.05)))
            let isEditing = draft.editing != nil
            if isEditing || !draft.text.isEmpty {
                HStack(spacing: 8) {
                    if isEditing {
                        Button("Cancel") { model.inbox.drafts[task.id] = nil }.glassButton()
                    }
                    Button(isEditing ? "Save" : "Comment") { model.sendComment(on: task.id) }
                        .glassButton(prominent: true)
                        .disabled(draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        .help("⌘Return")
                }
                .controlSize(.small)
            }
        }
    }

    /// Who the "@" can mean. A click must not take the caret out of the field, so these aren't buttons.
    private var people: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(choices.people.enumerated()), id: \.element.id) { index, member in
                HStack(spacing: 8) {
                    PersonPicture(member, size: 20)
                    Text(verbatim: member.name)
                    Spacer(minLength: 0)
                }
                .padding(.vertical, 4)
                .padding(.horizontal, 6)
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Color.accentColor.opacity(index == chosen ? 0.2 : 0)))
                .contentShape(Rectangle())
                .onTapGesture { choose(member) }
                .accessibilityElement(children: .combine)
                .accessibilityLabel("Mention \(member.name)")
                .accessibilityAddTraits(.isButton)
                .accessibilityAction(.default) { choose(member) }
            }
        }
    }

    private func typed(_ text: String) {
        var next = draft
        next.text = text
        model.inbox.drafts[task.id] = next == CommentDraft() ? nil : next
        chosen = 0
        guard let view = editor.view, view.isFocused else { return }
        let before = (view.string as NSString).substring(to: view.selectedRange().location)
        choices = model.mentionChoices(in: task.projectId, before: before)
    }

    private func choose(_ member: Member) {
        guard let view = editor.view else { return }
        let length = (choices.typed as NSString).length, caret = view.selectedRange().location
        choices = MentionChoices(typed: "", people: [])
        guard caret >= length else { return }
        view.window?.makeFirstResponder(view)
        view.insertText("@\(member.name) ", replacementRange: NSRange(location: caret - length, length: length))
    }

    private func edit(_ comment: Comment) {
        model.inbox.drafts[task.id] = CommentDraft(text: comment.text, editing: comment.id)
        if let view = editor.view { view.window?.makeFirstResponder(view) }
    }

    /// The keys that send, cancel, and go through the list of people. True when it took one.
    private func press(_ key: MarkdownKey) -> Bool {
        let count = choices.people.count
        switch key {
        case .send:
            model.sendComment(on: task.id)
        case .cancel where count > 0:
            choices = MentionChoices(typed: "", people: [])
        case .cancel where draft.editing != nil:
            model.inbox.drafts[task.id] = nil
        case .down where count > 0:
            chosen = (chosen + 1) % count
        case .up where count > 0:
            chosen = (chosen + count - 1) % count
        case .pick where count > 0:
            choose(choices.people[min(chosen, count - 1)])
        default:
            return false
        }
        return true
    }
}

private struct CommentRow: View {
    let model: AppModel
    let comment: Comment
    let edit: () -> Void
    let delete: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            if let member = model.people.first(where: { $0.id == comment.memberId }) {
                PersonPicture(member, size: 22)
            } else {
                Image(systemName: "person").foregroundStyle(.secondary).frame(width: 22, height: 22)
            }
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(verbatim: comment.who).font(.callout.weight(.semibold)).lineLimit(1)
                    Text(verbatim: when).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    Spacer(minLength: 0)
                    if comment.isMine {
                        Menu {
                            Button("Edit", action: edit)
                            Button("Delete…", role: .destructive, action: delete)
                        } label: {
                            Image(systemName: "ellipsis")
                        }
                        .glassMenu(circle: true)
                        .controlSize(.mini)
                        .help("Edit or delete this comment")
                        .accessibilityLabel("Edit or delete this comment")
                    }
                }
                MarkdownEditor(text: .constant(comment.text), isEditable: false, imagePath: model.noteImagePath, mentions: comment.mentions)
            }
        }
    }

    private var when: String {
        let date = comment.date.formatted(date: .abbreviated, time: .shortened)
        return comment.editedAt == nil ? date : "\(date) · edited"
    }
}
