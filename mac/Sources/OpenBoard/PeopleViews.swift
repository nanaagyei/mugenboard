import OpenBoardCore
import SwiftUI

/// Someone's emoji, or their initials, on their color.
struct PersonPicture: View {
    let name: String
    let color: String
    let icon: String
    var size: CGFloat = 18
    @Environment(\.self) private var environment

    var body: some View {
        let color = Palette.color(color)
        Group {
            if icon.isEmpty {
                let letters = initials(name: name)
                Text(verbatim: letters)
                    .font(.system(size: size * (letters.count > 1 ? 0.4 : 0.5), weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: size, height: size)
                    .background(Circle().fill(FieldColor(color, in: environment).base))
            } else {
                Text(verbatim: icon)
                    .font(.system(size: size * 0.6))
                    .frame(width: size, height: size)
                    .background(Circle().fill(color.opacity(0.3)))
            }
        }
        .accessibilityHidden(true)
    }
}

extension PersonPicture {
    init(_ member: Member, size: CGFloat = 18) {
        self.init(name: member.name, color: member.color, icon: member.icon, size: size)
    }
}

/// Who a card or row is assigned to: their picture, and their name as a tooltip.
struct AssigneePicture: View {
    let member: Member
    var size: CGFloat = 18

    var body: some View {
        PersonPicture(member, size: size)
            .help(member.isMe ? "Assigned to you" : "Assigned to \(member.name)")
            .accessibilityElement()
            .accessibilityLabel("Assigned to \(member.name)")
    }
}

/// A work item's Assign To menu: the person at this Mac first, then everyone else in the project.
struct AssignMenu: View {
    let model: AppModel
    let task: TaskItem

    var body: some View {
        let people = model.people(inProject: task.projectId)
        Menu("Assign To") {
            Toggle("Me", isOn: Binding(get: { model.isMine(task) }, set: { _ in model.assignToMe(task) }))
            ForEach(people.filter { !$0.isMe }, id: \.id) { member in
                Toggle(member.name, isOn: Binding(
                    get: { task.assigneeId == member.id },
                    set: { _ in model.assign(task, to: member.id) }
                ))
            }
            Divider()
            Toggle("No One", isOn: Binding(get: { task.assigneeId == nil }, set: { _ in model.assign(task, to: nil) }))
            if let project = model.project(of: task) {
                Divider()
                Button("People in This Project…") { model.projectBeingEdited = project }
            }
        }
    }
}

/// Settings › General: the person at this Mac. The name saves on Return or on leaving the field; the
/// picture and color at once, when there is a name.
struct YouSection: View {
    let model: AppModel
    @ViewState private var draft: Profile
    @ViewState private var isPicking = false
    @FocusState private var isNaming: Bool

    init(model: AppModel) {
        self.model = model
        _draft = State(initialValue: model.profile)
    }

    var body: some View {
        Section {
            LabeledContent(SettingEntry.you.title) {
                HStack(spacing: 8) {
                    Button { isPicking = true } label: {
                        PersonPicture(name: draft.name, color: draft.color, icon: draft.icon, size: 26)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .help("Choose an emoji and a color")
                    .accessibilityLabel("Picture")
                    .appKitPopover(isPresented: $isPicking, arrowEdge: .bottom) { picker }
                    TextField("Name", text: $draft.name, prompt: Text("Not set"))
                        .labelsHidden()
                        .multilineTextAlignment(.trailing)
                        .frame(width: 180)
                        .focused($isNaming)
                        .onSubmit(save)
                }
            }
            .settingAnchor(.you)
        } footer: {
            Text("Shows in History on what you and your agents do, and on work items assigned to you. It stays on this Mac until you share a project.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onChange(of: isNaming) { if !isNaming { save() } }
        .onChange(of: draft.icon) { save() }
        .onChange(of: draft.color) { save() }
        .onChange(of: model.profile) { draft = model.profile }
    }

    private var picker: some View {
        VStack(spacing: 0) {
            IconPicker(icon: $draft.icon, onlyEmoji: true)
            Divider()
            ColorSwatches(selection: $draft.color).padding(10)
        }
    }

    private func save() {
        guard draft != model.profile else { return }
        // Without a name there is no one to save yet, and an emptied field means the old name.
        guard !draft.name.trimmingCharacters(in: .whitespaces).isEmpty else {
            if !model.profile.name.isEmpty { draft.name = model.profile.name }
            return
        }
        model.saveProfile(draft)
        draft = model.profile
    }
}

/// Project Settings › People. Everything here saves at once.
struct ProjectPeopleSection: View {
    let model: AppModel
    let project: Project
    @ViewState private var newName = ""
    @ViewState private var removing: Member?

    var body: some View {
        Section {
            ForEach(model.people.filter { $0.projectId == project.id }, id: \.id) { member in
                PersonRow(model: model, member: member) { removing = member }
            }
            HStack(spacing: 8) {
                Image(systemName: "person.badge.plus").foregroundStyle(.secondary).frame(width: 24)
                TextField("Add someone", text: $newName, prompt: Text("Add someone by name"))
                    .labelsHidden()
                    .textFieldStyle(.plain)
                    .onSubmit(add)
                Button("Add", action: add)
                    .disabled(newName.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        } header: {
            Text("People")
        } footer: {
            Text("Their names are for this board only; no one is told or invited.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .confirmationDialog(
            "Remove \(removing?.name ?? "")?",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            presenting: removing
        ) { member in
            Button("Remove", role: .destructive) { model.removePerson(member) }
        } message: { _ in
            Text("Their open work items become unassigned. Their name stays in History.")
        }
    }

    private func add() {
        guard !newName.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        if model.addPerson(named: newName, to: project) { newName = "" }
    }
}

private struct PersonRow: View {
    let model: AppModel
    let member: Member
    let remove: () -> Void
    @ViewState private var name: String
    @FocusState private var isNaming: Bool

    init(model: AppModel, member: Member, remove: @escaping () -> Void) {
        self.model = model
        self.member = member
        self.remove = remove
        _name = State(initialValue: member.name)
    }

    private var isRemoved: Bool { member.state == .removed }

    var body: some View {
        HStack(spacing: 8) {
            PersonPicture(member, size: 24).opacity(isRemoved ? 0.5 : 1)
            if isRemoved || member.isMe {
                Text(member.name).foregroundStyle(isRemoved ? .secondary : .primary)
                Spacer()
                Text(isRemoved ? "Removed" : "You").foregroundStyle(.secondary)
            } else {
                TextField("Name", text: $name)
                    .labelsHidden()
                    .textFieldStyle(.plain)
                    .focused($isNaming)
                    .onSubmit(rename)
            }
            if isRemoved {
                Button("Bring Back") { model.returnPerson(member) }
            } else if member.isMe {
                Button("Change…") { model.showYou() }
            } else {
                Menu {
                    if !model.profile.name.isEmpty {
                        Button("This Is Me") { model.setThisIsMe(member) }
                    }
                    Button("Remove…", role: .destructive, action: remove)
                } label: {
                    Image(systemName: "ellipsis")
                }
                .glassMenu(circle: true)
                .controlSize(.small)
                .help("Change this person")
                .accessibilityLabel("Change \(member.name)")
            }
        }
        .onChange(of: isNaming) { if !isNaming { rename() } }
        .onChange(of: member.name) { name = member.name }
    }

    private func rename() {
        guard name != member.name else { return }
        guard !name.trimmingCharacters(in: .whitespaces).isEmpty else {
            name = member.name
            return
        }
        var edited = member
        edited.name = name
        model.updatePerson(edited)
        name = model.people.first { $0.id == member.id }?.name ?? member.name
    }
}

/// Assign to Me before this Mac's person has a name.
struct NamePrompt: ViewModifier {
    let model: AppModel
    @ViewState private var name = ""

    func body(content: Content) -> some View {
        content
            .alert("What’s Your Name?", isPresented: isPresent(model, \.taskWaitingForName), presenting: model.taskWaitingForName) { task in
                TextField("Name", text: $name)
                Button("Save") {
                    guard !name.trimmingCharacters(in: .whitespaces).isEmpty else { return }
                    model.setName(name, thenAssign: task)
                }
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text("It shows on what you do and on work items assigned to you. Change it in Settings.")
            }
    }
}
