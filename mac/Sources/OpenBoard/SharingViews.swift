import AppKit
import OpenBoardCore
import SwiftUI

// MARK: Shared parts

/// Has to show wherever people share.
private struct SharingWarning: View {
    var body: some View {
        Label {
            Text(verbatim: sharingWarning())
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
        }
    }
}

private struct SharingProblem: View {
    let text: String?

    var body: some View {
        if let text {
            Text(verbatim: text)
                .foregroundStyle(.red)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

private struct SharingProgress: View {
    let text: String

    var body: some View {
        HStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Text(verbatim: text).foregroundStyle(.secondary)
        }
    }
}

/// The code two people compare, on both of their screens.
private struct SharingCode: View {
    let code: String

    var body: some View {
        Text(verbatim: code)
            .font(.system(size: 28, weight: .semibold, design: .monospaced))
            .textSelection(.enabled)
            .fixedSize()
            .frame(maxWidth: .infinity)
            .accessibilityLabel("Code \(code)")
    }
}

/// A sheet as tall as what it says, with its buttons at the bottom.
private struct SharingFrame<Content: View, Buttons: View>: View {
    var step: String?
    let title: String
    var width: CGFloat = 480
    @ViewBuilder let content: Content
    @ViewBuilder let buttons: Buttons

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 4) {
                if let step { Text(step).font(.caption).foregroundStyle(.secondary) }
                Text(verbatim: title).font(.headline)
            }
            content
            HStack { buttons }.padding(.top, 4)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(20)
        .frame(width: width)
        .fixedSize(horizontal: false, vertical: true)
    }
}

private extension Text {
    /// Wraps instead of being cut short in a sheet that is as tall as its content.
    func wraps() -> some View { fixedSize(horizontal: false, vertical: true) }

    func aside() -> some View { font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
}

/// Up to three people of a shared project, the others first: people know they are in themselves.
struct SharedFaces: View {
    let model: AppModel
    let shared: SharedProject
    var size: CGFloat = 20
    private static let most = 3

    var body: some View {
        let here = model.people.filter { shared.people.contains($0.id) }
        let faces = here.filter { !$0.isMe } + here.filter(\.isMe)
        HStack(spacing: 2) {
            ForEach(faces.prefix(Self.most), id: \.id) { PersonPicture($0, size: size).help($0.name) }
            if faces.count > Self.most {
                Text("+\(faces.count - Self.most)").font(.caption).foregroundStyle(.secondary)
            }
        }
        .accessibilityElement()
        .accessibilityLabel(Text(verbatim: "Shared with " + here.filter { !$0.isMe }.map(\.name).joined(separator: ", ")))
    }
}

/// The faces in a shared project's header, and a few words when there is something to say.
struct SharedButton: View {
    let model: AppModel
    let project: Project
    let shared: SharedProject

    var body: some View {
        Button { model.showPeople(of: project) } label: {
            HStack(spacing: 6) {
                if shared.state == .attention {
                    Image(systemName: shared.state.symbol).foregroundStyle(.orange)
                }
                if !shared.words.isEmpty { Text(verbatim: shared.words) }
                SharedFaces(model: model, shared: shared, size: 18)
            }
        }
        .glassButton()
        .help("Shared. \(shared.line)")
    }
}

/// Projects this Mac asked to join, in the sidebar until they arrive.
struct JoiningRows: View {
    let model: AppModel

    var body: some View {
        let joining = model.sharing.joining
        if !joining.isEmpty {
            SidebarSection(model: model, id: "joining", title: "Joining") {
                ForEach(joining, id: \.number) { shared in
                    SidebarRow(title: shared.displayName, symbol: "clock", detail: "Waiting", isSelected: false) {
                        model.sharingSheet = .joining(shared.number)
                    }
                    .help(shared.line)
                }
            }
        }
    }
}

/// "Ben changed the title too", above a work item's fields until someone here looked at both.
struct TaskClashRows: View {
    let model: AppModel
    let task: TaskItem

    var body: some View {
        let clashes = model.clashes(of: task)
        if !clashes.isEmpty {
            GlassGroup {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(clashes, id: \.field) { clash in
                        HStack(spacing: 8) {
                            Image(systemName: "person.2").foregroundStyle(.secondary)
                            Text(verbatim: "\(clash.who) changed the \(clash.field) too").wraps()
                            Spacer(minLength: 0)
                            Button("View Both") { model.sharingSheet = .both(task, clash) }
                                .glassButton()
                                .controlSize(.small)
                        }
                    }
                }
                .padding(12)
            }
        }
    }
}

// MARK: The sheets

struct SharingSheets: ViewModifier {
    @Bindable var model: AppModel

    func body(content: Content) -> some View {
        content.sheet(item: $model.sharingSheet) { sheet in
            switch sheet {
            case .share(let project, let step, let place): ShareProjectSheet(model: model, project: project, step: step, place: place)
            case .invite(let project, let forMe, let link): InviteSheet(model: model, project: project, forMe: forMe, link: link)
            case .letIn(let project, let request): LetInSheet(model: model, project: project, request: request)
            case .join(let link): JoinSheet(model: model, link: link)
            case .joining(let number): JoiningSheet(model: model, number: number)
            case .leave(let project): LeaveSheet(model: model, project: project)
            case .both(let task, let clash): BothSheet(model: model, task: task, clash: clash)
            case .guide: SharingGuideSheet(model: model)
            }
        }
    }
}

/// Share Project: your name and where it's stored, the check, what everyone will see, and the first
/// invitation.
private struct ShareProjectSheet: View {
    let model: AppModel
    let project: Project
    @ViewState private var step: ShareStep
    @ViewState private var name: String
    @ViewState private var place: SharePlace
    @ViewState private var problem: String?
    /// Asked only while there is none, and then for as long as the sheet is open.
    private let asksForName: Bool
    @Environment(\.dismiss) private var dismiss

    /// Where a new private repository is made. The project's name isn't told to GitHub.
    private static let newRepository = "https://github.com/new?visibility=private"

    init(model: AppModel, project: Project, step: ShareStep, place: SharePlace) {
        self.model = model
        self.project = project
        _place = State(initialValue: place)
        asksForName = model.profile.name.isEmpty
        _step = State(initialValue: step)
        _name = State(initialValue: model.profile.name)
    }

    var body: some View {
        switch step {
        case .choose: choose
        case .checking(let place):
            SharingFrame(step: "Step 2 of 4", title: "Checking That It Works") {
                SharingProgress(text: place.isRelay ? "Asking the relay…" : "Asking the repository, with your own Git sign-in…")
            } buttons: {
                Spacer()
                cancel
            }
        case .explain(let place): explain(place)
        case .sending:
            SharingFrame(step: "Step 3 of 4", title: "What Will Be Shared") {
                SharingProgress(text: "Encrypting and sending the project…")
            } buttons: { EmptyView() }
        case .shared: shared
        }
    }

    private var cancel: some View {
        Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
    }

    private var choose: some View {
        SharingFrame(step: "Step 1 of 4", title: "Share \(project.name): Choose Where It’s Stored") {
            GlassTabs(selection: isRelay, options: [(false, "Git Repository"), (true, "Relay")])
            Text(place.isRelay
                ? "The project travels through a relay, a small server that you or someone you know runs. It passes everything on and can read none of it."
                : "The project travels through a Git repository that you and the people you invite can write to. Make a new, empty, private one for it. What’s stored there is encrypted.")
                .wraps()
            if asksForName {
                TextField("Your name", text: $name, prompt: Text("Your name, as others see it"))
                    .textFieldStyle(.roundedBorder)
            }
            if place.isRelay {
                TextField("Relay", text: $place.address, prompt: Text(verbatim: "https://relay.example.org"))
                    .textFieldStyle(.roundedBorder)
                    .onSubmit(check)
                SecureField("Password", text: password, prompt: Text("Password: whoever runs the relay has it"))
                    .textFieldStyle(.roundedBorder)
                    .onSubmit(check)
                Text("People you invite don’t need the password.").aside()
            } else {
                TextField("Repository", text: $place.address, prompt: Text(verbatim: "https://… or git@example.org:team/board.git"))
                    .textFieldStyle(.roundedBorder)
                    .onSubmit(check)
            }
            SharingProblem(text: problem)
        } buttons: {
            if !place.isRelay {
                Button("New Repository on GitHub…") {
                    if let url = URL(string: Self.newRepository) { NSWorkspace.shared.open(url) }
                }
            }
            SharingGuideButton()
            Spacer()
            cancel
            Button("Continue", action: check)
                .keyboardShortcut(.defaultAction)
                .disabled(typed == nil)
        }
    }

    /// Neither address is of use to the other, so changing it keeps nothing typed.
    private var isRelay: Binding<Bool> {
        Binding(get: { place.isRelay }, set: { wantsRelay in
            guard wantsRelay != place.isRelay else { return }
            place = SharePlace(password: wantsRelay ? "" : nil)
            problem = nil
        })
    }

    private var password: Binding<String> {
        Binding(get: { place.password ?? "" }, set: { place.password = $0 })
    }

    /// What was typed, without spaces around it. Nothing while a part is missing.
    private var typed: SharePlace? {
        let typed = SharePlace(
            address: place.address.trimmingCharacters(in: .whitespacesAndNewlines),
            password: place.password?.trimmingCharacters(in: .whitespacesAndNewlines))
        return typed.address.isEmpty || typed.password == "" ? nil : typed
    }

    private func explain(_ place: SharePlace) -> some View {
        SharingFrame(step: "Step 3 of 4", title: "What Will Be Shared") {
            Text(verbatim: (try? model.sharing.hub.whatIsShared(projectId: project.id)) ?? "").wraps()
            Text(verbatim: "Stored in \(place.address)").aside()
            SharingWarning()
        } buttons: {
            Button("Back") { step = .choose }
            Spacer()
            cancel
            Button("Share Project") {
                step = .sending(place)
                let id = project.id
                run(then: .shared) { hub in
                    if let password = place.password {
                        try hub.shareRelay(projectId: id, address: place.address, password: password)
                    } else {
                        try hub.share(projectId: id, address: place.address)
                    }
                }
            }
            .keyboardShortcut(.defaultAction)
        }
    }

    private var shared: some View {
        SharingFrame(step: "Step 4 of 4", title: "\(project.name) Is Shared") {
            Text("Now invite someone. Each invitation is for one person, and you let them in yourself.").wraps()
        } buttons: {
            Spacer()
            Button("Later", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
            Button("Invite Someone…") { model.sharingSheet = .invite(project, forMe: false) }
                .keyboardShortcut(.defaultAction)
        }
    }

    private func check() {
        guard let place = typed else { return }
        problem = model.problemSaving(name: name)
        guard problem == nil else { return }
        step = .checking(place)
        run(then: .explain(place)) { hub in
            if let password = place.password {
                try hub.checkRelay(address: place.address, password: password)
            } else {
                try hub.check(address: place.address)
            }
        }
    }

    /// Goes on when it worked, and back to the first step with the reason when it didn't.
    private func run(then next: ShareStep, _ job: @escaping @Sendable (SharingHub) throws -> Void) {
        let hub = model.sharing.hub
        Task {
            do {
                try await offMain { try job(hub) }
                step = next
            } catch {
                problem = error.userMessage
                step = .choose
            }
            model.reload()
        }
    }
}

/// Makes a link and shows it, once: it isn't kept anywhere.
private struct InviteSheet: View {
    let model: AppModel
    let project: Project
    let forMe: Bool
    @ViewState private var link: String?
    @ViewState private var problem: String?
    @ViewState private var hasAsked = false
    @ViewState private var hasCopied = false

    init(model: AppModel, project: Project, forMe: Bool, link: String?) {
        self.model = model
        self.project = project
        self.forMe = forMe
        _link = State(initialValue: link)
    }

    var body: some View {
        SharingFrame(title: forMe ? "Add Another Computer" : "Invite Someone to \(project.name)") {
            if let link {
                Text(verbatim: whatToDo).wraps()
                HStack {
                    Text(verbatim: link)
                        .font(.callout.monospaced())
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button(hasCopied ? "Copied" : "Copy Link") {
                        copyToPasteboard(link)
                        hasCopied = true
                    }
                }
                Text(forMe
                    ? "When you open it there, you get a code. Compare it with the one here, then let that computer in under People. The link isn’t shown again."
                    : "When they open it, they get a code. Ask them for it by phone or in person, then let them in under People. The link isn’t shown again.")
                    .aside()
            } else if let problem {
                SharingProblem(text: problem)
            } else {
                SharingProgress(text: "Making a link…")
            }
        } buttons: {
            SharingGuideButton()
            Spacer()
            // People is where they are let in.
            Button("Done") { model.showPeople(of: project) }.keyboardShortcut(.defaultAction)
        }
        .task { await make() }
    }

    private var whatToDo: String {
        if forMe { return "Open this link in Mugen on your other computer. It works once, within 7 days." }
        let text = "Send this link to one person. It works once, within 7 days."
        return model.sharing.isOnRelay(project.id) ? text : text + " They also need access to the repository: add them there."
    }

    private func make() async {
        guard link == nil, !hasAsked else { return }
        // Once, even if the sheet shows again: every link is a new invitation.
        hasAsked = true
        let hub = model.sharing.hub, id = project.id, forMe = forMe
        do {
            link = try await offMain { try hub.invite(projectId: id, forMe: forMe) }
        } catch {
            problem = error.userMessage
        }
        model.reload()
    }
}

/// Someone who asks to join: who they are here, after the codes were compared.
private struct LetInSheet: View {
    let model: AppModel
    let project: Project
    let request: SharingRequest
    /// On the board by name only, so they could be the one who asks.
    private let others: [Member]
    @ViewState private var member: String?

    init(model: AppModel, project: Project, request: SharingRequest) {
        self.model = model
        self.project = project
        self.request = request
        let joined = Set(model.sharing.people(of: project.id)?.people.map(\.id) ?? [])
        let others = model.people(inProject: project.id).filter { !joined.contains($0.id) }
        self.others = others
        _member = State(initialValue: others.first {
            $0.name.compare(request.name, options: .caseInsensitive) == .orderedSame
        }?.id)
    }

    var body: some View {
        let who = request.displayName
        SharingFrame(title: "Let \(who) In?", width: 440) {
            Text(verbatim: "Only if \(who) reads you this same code from their screen:").wraps()
            SharingCode(code: request.code)
            if request.person == nil, !others.isEmpty {
                Picker("This is", selection: $member) {
                    Text(verbatim: "\(who), someone new").tag(String?.none)
                    ForEach(others, id: \.id) { Text(verbatim: "\($0.name), already on the board").tag(Optional($0.id)) }
                }
            }
            Text(request.person == nil
                ? "They get the whole project, and everything that changes in it from now on."
                : "This is another computer of someone who is in already.")
                .aside()
        } buttons: {
            Spacer()
            Button("Cancel", role: .cancel) { model.showPeople(of: project) }.keyboardShortcut(.cancelAction)
            Button("Let In", action: letIn).keyboardShortcut(.defaultAction)
        }
    }

    private func letIn() {
        let code = request.code, member = request.person == nil ? member : nil
        model.showPeople(of: project)
        Task {
            await model.tellOthers(of: project, "Letting them in…") { hub, id in
                try hub.letIn(projectId: id, code: code, member: member)
            }
        }
    }
}

/// Join a Shared Project: from a link that was opened, or by pasting it. Nothing is asked of anyone
/// before Ask to Join.
private struct JoinSheet: View {
    let model: AppModel
    @ViewState private var link: String
    @ViewState private var about: SharingLink?
    @ViewState private var problem: String?
    @ViewState private var name: String
    @ViewState private var isAsking = false
    @Environment(\.dismiss) private var dismiss

    init(model: AppModel, link: String) {
        self.model = model
        _link = State(initialValue: link)
        _name = State(initialValue: model.profile.name)
        guard !link.isEmpty else { return }
        do {
            _about = State(initialValue: try readSharingLink(link: link))
        } catch {
            _problem = State(initialValue: error.userMessage)
        }
    }

    var body: some View {
        if let about { confirm(about) } else { paste }
    }

    private var cancel: some View {
        Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
    }

    private var paste: some View {
        SharingFrame(title: "Join a Shared Project") {
            Text("Paste the invitation someone sent you.")
            TextField("Invitation", text: $link, prompt: Text(verbatim: "mugen://join#…"))
                .textFieldStyle(.roundedBorder)
                .onSubmit(read)
            SharingProblem(text: problem)
        } buttons: {
            SharingGuideButton()
            Spacer()
            cancel
            Button("Continue", action: read)
                .keyboardShortcut(.defaultAction)
                .disabled(link.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
    }

    private func confirm(_ about: SharingLink) -> some View {
        SharingFrame(step: "Join a Shared Project", title: about.project.isEmpty ? "A shared project" : about.project) {
            Text(verbatim: "\(about.from.isEmpty ? "Someone" : about.from) invites you to this project.").wraps()
            Text(verbatim: "Stored in \(about.address)").aside()
            LabeledContent("Your name") {
                TextField("Your name", text: $name, prompt: Text("What the others see"))
                    .labelsHidden()
                    .textFieldStyle(.roundedBorder)
                    .onSubmit(ask)
            }
            Text("""
                Everyone in the project sees what you do in it and gets the files you attach. They see none of your \
                other projects.
                """).aside()
            SharingWarning()
            SharingProblem(text: problem)
            if isAsking { SharingProgress(text: "Asking to join…") }
        } buttons: {
            Spacer()
            cancel
            Button("Ask to Join", action: ask).keyboardShortcut(.defaultAction)
        }
        .disabled(isAsking)
    }

    private func read() {
        do {
            about = try readSharingLink(link: link)
            problem = nil
        } catch {
            problem = error.userMessage
        }
    }

    private func ask() {
        problem = model.problemSaving(name: name)
        guard problem == nil, !isAsking else { return }
        isAsking = true
        let hub = model.sharing.hub, link = link
        Task {
            defer { isAsking = false }
            do {
                let code = try await offMain { try hub.join(link: link) }
                model.reload()
                // Unless something else was opened meanwhile.
                guard case .join = model.sharingSheet else { return }
                model.sharingSheet = model.sharing.joining.first { $0.code == code }.map { .joining($0.number) }
            } catch {
                problem = error.userMessage
            }
        }
    }
}

/// A project this Mac asked to join, until it's here.
private struct JoiningSheet: View {
    let model: AppModel
    let number: String
    @ViewState private var isCanceling = false
    @ViewState private var problem: String?
    @Environment(\.dismiss) private var dismiss

    private var shared: SharedProject? { model.sharing.projects.first { $0.number == number } }

    var body: some View {
        SharingFrame(title: "Joining \(shared?.displayName ?? "")", width: 440) {
            if let shared {
                if shared.code.isEmpty {
                    Text(verbatim: shared.line).wraps()
                } else {
                    Text(verbatim: "Tell \(shared.inviter) this code, by phone or in person:").wraps()
                    SharingCode(code: shared.code)
                    Text(verbatim: "The project appears here once \(shared.inviter) lets you in. You can close this window.").wraps()
                    Text(verbatim: shared.line).aside()
                }
            }
            SharingProblem(text: problem)
        } buttons: {
            Button("Cancel Request…") { isCanceling = true }
            Spacer()
            Button("Close") { dismiss() }.keyboardShortcut(.defaultAction)
        }
        .task { await model.keepAskingToJoin(number) }
        .onChange(of: shared?.projectId) { _, arrived in
            guard let arrived else { return }
            model.sharingSheet = nil
            model.destination = .project(arrived)
        }
        .onChange(of: shared == nil) { _, isGone in if isGone { dismiss() } }
        .confirmationDialog("Cancel your request?", isPresented: $isCanceling) {
            Button("Cancel Request", role: .destructive, action: cancelRequest)
            Button("Keep Waiting", role: .cancel) {}
        } message: {
            Text("To join later you need a new link.")
        }
    }

    private func cancelRequest() {
        let hub = model.sharing.hub, number = number
        Task {
            do {
                try await offMain { try hub.forgetRequest(number: number) }
            } catch {
                problem = error.userMessage
            }
            model.reload()
        }
    }
}

/// Leaving, after asking what becomes of the project on this Mac.
private struct LeaveSheet: View {
    let model: AppModel
    let project: Project
    @ViewState private var question: LeaveQuestion?
    @ViewState private var isLeaving = false
    @ViewState private var problem: String?
    @Environment(\.dismiss) private var dismiss

    init(model: AppModel, project: Project) {
        self.model = model
        self.project = project
        _question = State(initialValue: model.sharing.people(of: project.id).map {
            LeaveQuestion(project: project.name, people: $0, isOut: model.sharing.shared(project.id)?.isOut ?? false,
                          isOnRelay: model.sharing.isOnRelay(project.id))
        })
    }

    var body: some View {
        SharingFrame(title: question?.title ?? "This Project Isn’t Shared", width: 460) {
            if let question { Text(verbatim: question.detail).wraps() }
            SharingProblem(text: problem)
            if isLeaving { SharingProgress(text: "Leaving…") }
        } buttons: {
            if let remove = question?.remove {
                Button(remove, role: .destructive) { leave(delete: true) }
            }
            Spacer()
            Button(question?.keep == nil ? "OK" : "Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
            if let keep = question?.keep {
                Button(keep) { leave(delete: false) }.keyboardShortcut(.defaultAction)
            }
        }
        .disabled(isLeaving)
    }

    private func leave(delete: Bool) {
        let hub = model.sharing.hub, id = project.id, onlyHere = question?.onlyHere ?? false
        isLeaving = true
        problem = nil
        Task {
            defer { isLeaving = false }
            do {
                try await offMain {
                    if onlyHere {
                        try hub.stopHere(projectId: id, delete: delete)
                    } else {
                        try hub.leave(projectId: id, delete: delete)
                    }
                }
                dismiss()
            } catch {
                if onlyHere { problem = error.userMessage } else { question = LeaveQuestion(couldNotTell: error.userMessage) }
            }
            model.reload()
        }
    }
}

/// View Both: what this person and someone else made of one field, side by side.
private struct BothSheet: View {
    let model: AppModel
    let task: TaskItem
    let clash: SharingClash
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SharingFrame(step: model.identifier(of: task), title: "\(clash.who) Changed the \(clash.field) Too", width: 640) {
            Text("You both changed it before seeing the other’s. The newest one is on the board. Both stay in History.").aside()
            HStack(alignment: .top, spacing: 16) {
                side("Yours", clash.mine, isOnBoard: clash.mineCounts)
                Divider()
                side("From \(clash.who)", clash.theirs, isOnBoard: !clash.mineCounts)
            }
        } buttons: {
            Spacer()
            Button("Decide Later", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
        }
    }

    private func side(_ title: String, _ value: String, isOnBoard: Bool) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(verbatim: title).fontWeight(.semibold)
                Spacer()
                if isOnBoard { Text("On the board").font(.caption).foregroundStyle(.secondary) }
            }
            ScrollView {
                Text(verbatim: value.isEmpty ? "Nothing" : value)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(height: value.count > 200 ? 260 : 90)
            Button(isOnBoard ? "Keep This" : "Use This Instead") {
                model.settle(clash, of: task, swap: !isOnBoard)
                dismiss()
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: Project Settings › People

/// How sharing is doing and what can be done about it, above the people. `open` shows a sheet.
struct SharingStatusRows: View {
    let model: AppModel
    let project: Project
    let open: (SharingSheet) -> Void

    var body: some View {
        if let shared = model.sharing.shared(project.id) {
            let hasInvitations = model.sharingPeople(of: project)?.invitations.isEmpty == false
            HStack(spacing: 8) {
                if let working = model.sharing.working[project.id] {
                    SharingProgress(text: working)
                    Spacer()
                } else {
                    Image(systemName: shared.state.symbol)
                        .foregroundStyle(shared.state == .attention ? AnyShapeStyle(.orange) : AnyShapeStyle(.secondary))
                        .frame(width: 24)
                    Text(verbatim: shared.line).wraps()
                    Spacer()
                    if !shared.isOut { Button("Sync Now") { model.syncShared(project) } }
                }
            }
            // While an invitation is open, more often than the project syncs by itself.
            .task(id: hasInvitations) {
                if hasInvitations { await model.keepLookingForRequests(of: project) }
            }
            HStack {
                if shared.isOwner { Button("Invite Someone…") { open(.invite(project, forMe: false)) } }
                // Everyone adds their own computers; other people are an owner's to invite.
                if !shared.isOut { Button("Add My Other Computer…") { open(.invite(project, forMe: true)) } }
                Spacer()
                Button(shared.people.count > 1 ? "Leave…" : "Stop Sharing…") { open(.leave(project)) }
            }
            ForEach(model.sharing.requests(of: project.id), id: \.code) { request in
                HStack(spacing: 8) {
                    Image(systemName: "person.crop.circle.badge.questionmark").foregroundStyle(.tint).frame(width: 24)
                    Text(verbatim: request.line).wraps()
                    Spacer()
                    if request.canLetIn { Button("Let In…") { open(.letIn(project, request)) } }
                }
            }
        } else {
            LabeledContent {
                Button("Share Project…") { open(.share(project)) }
            } label: {
                Text("Only on this Mac").foregroundStyle(.secondary)
            }
        }
    }
}

/// Invitations nobody has used yet.
struct SharingInvitationRows: View {
    let model: AppModel
    let project: Project

    var body: some View {
        ForEach(model.sharingPeople(of: project)?.invitations ?? [], id: \.id) { invitation in
            let whose = invitation.person.flatMap { id in model.people.first { $0.id == id }?.name }
            HStack(spacing: 8) {
                Image(systemName: "envelope").frame(width: 24)
                Text(verbatim: "\(whose.map { "Another computer of \($0)" } ?? "An open invitation"). \(invitation.ends)")
                Spacer()
                Button("Cancel") {
                    let number = invitation.id
                    Task {
                        await model.tellOthers(of: project, "Canceling the invitation…") { hub, id in
                            try hub.cancelInvitation(projectId: id, invitation: number)
                        }
                    }
                }
                .help("Cancel this invitation")
            }
            .foregroundStyle(.secondary)
        }
    }
}

/// The note under People, with the warning while the project is shared.
struct SharingFootnote: View {
    let isShared: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(isShared
                ? "Whoever joined changes their own name. Someone who is only on the board has a name here and sees nothing."
                : "Their names are for this board only; no one is told or invited.")
            if isShared { Text(verbatim: sharingWarning()) }
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .multilineTextAlignment(.leading)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Shows the guide over the step it's opened from, which keeps what was typed.
private struct SharingGuideButton: View {
    @ViewState private var isShown = false

    var body: some View {
        Button("Step-by-Step Guide") { isShown = true }
            .sheet(isPresented: $isShown) { SharingGuideSheet(model: nil) }
    }
}

/// How a team comes to work on one board, in the core's words. Opened by itself, it has a `model` and
/// offers the two ways to start.
private struct SharingGuideSheet: View {
    let model: AppModel?
    private let guide = sharingGuide()
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SharingFrame(title: "Share a Board with Your Team", width: 540) {
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    Text(verbatim: guide.about).wraps()
                    ForEach(guide.parts, id: \.first) { part in
                        Text(verbatim: part.title).font(.headline).padding(.top, 8)
                        ForEach(Array(part.steps.enumerated()), id: \.offset) { index, step in
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Text(verbatim: "\(Int(part.first) + index).")
                                    .monospacedDigit()
                                    .foregroundStyle(.secondary)
                                    .frame(width: 24, alignment: .trailing)
                                Text(verbatim: step).wraps()
                            }
                        }
                    }
                    Text("Good to Know").font(.headline).padding(.top, 8)
                    ForEach(guide.notes, id: \.self) { Text(verbatim: $0).aside() }
                }
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.trailing, 12)
            }
            .frame(height: 440)
        } buttons: {
            if let model {
                Button("Join a Shared Project…") { model.sharingSheet = .join(link: "") }
                if let project = model.spaceProject, !model.isShared(project) {
                    Button("Share \(project.name)…") { model.showSharing(of: project) }
                }
            }
            Spacer()
            Button("Close") { dismiss() }.keyboardShortcut(.defaultAction)
        }
    }
}
