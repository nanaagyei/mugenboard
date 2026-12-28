#if TEST_TOOLS
import AppKit
import OpenBoardCore

/// Sharing in snapshot runs, with made-up people and states: no repository, and no keys in the Keychain.
/// Saves `share-*.png`, `news-*.png`, `reminder-*.png`, and `attachments-shared-*.png`, and logs `SHARING` lines that check ⇧⌘S and ⌥⌘J and `NEWS` lines for ⌘5 and ⌥⌘U.
extension SnapshotRunner {
    static func captureSharing(model: AppModel, window: NSWindow, output: URL) async {
        guard let project = model.projects.first else { return }
        model.destination = .project(project.id)
        model.projectTab = .workItems
        guard let task = model.tasks.first(where: { $0.status != .done }) else { return }

        // ⇧⌘S opens Share Project, and ⌥⌘J takes its place.
        press("s", [.command, .shift])
        try? await Task.sleep(for: .milliseconds(900))
        var opened = false
        if case .share = model.sharingSheet { opened = window.attachedSheet != nil }
        press("j", [.command, .option])
        try? await Task.sleep(for: .milliseconds(900))
        var swapped = false
        if case .join = model.sharingSheet { swapped = window.attachedSheet != nil }
        model.sharingSheet = nil
        try? await Task.sleep(for: .milliseconds(500))
        if !(opened && swapped) { failures += 1 }
        log("\(opened && swapped ? "" : "FAIL ")SHARING ⇧⌘S opened Share Project \(opened), then ⌥⌘J took its place \(swapped)")

        model.saveProfile(Profile(name: "Ama Mensah", color: "teal", icon: "🌍"))
        // The shots of people before these removed some of them.
        for member in model.people where member.projectId == project.id && member.state == .removed { model.returnPerson(member) }
        let known = Set(model.people(inProject: project.id).map(\.name))
        for name in ["Ben Osei", "Kofi", "Esi Boateng"] where !known.contains(name) { model.addPerson(named: name, to: project) }
        let members = model.people(inProject: project.id)
        guard let me = members.first(where: \.isMe), let ben = members.first(where: { $0.name == "Ben Osei" }),
              let kofi = members.first(where: { $0.name == "Kofi" }) else {
            failures += 1
            log("FAIL SHARING the made-up people aren't on the board")
            return
        }
        func shared(_ state: SharingState, _ line: String, waiting: UInt32 = 0, asking: UInt32 = 0) -> SharedProject {
            SharedProject(number: "n1", projectId: project.id, name: "", from: "", code: "", state: state, line: line,
                          waiting: waiting, people: [me.id, ben.id, kofi.id], isOut: false, isOwner: true, asking: asking)
        }
        let joining = SharedProject(
            number: "n2", projectId: nil, name: "Field Notes", from: "Ben Osei", code: "K7QF-M2XD", state: .joining,
            line: "Waiting to be let in.", waiting: 0, people: [], isOut: false, isOwner: false, asking: 0)
        let people = SharingPeople(
            people: [
                SharingPerson(id: me.id, isMe: true, isOwner: true, computers: 2),
                SharingPerson(id: ben.id, isMe: false, isOwner: false, computers: 1),
                SharingPerson(id: kofi.id, isMe: false, isOwner: true, computers: 1),
            ],
            invitations: [SharingInvitation(id: "i1", person: nil, ends: "Ends in 6 days.")])
        let request = SharingRequest(name: "Esi Boateng", code: "R4TB-9WQC", person: nil, contested: false, expired: false)
        let clash = SharingClash(field: "title", who: "Ben Osei", mine: task.title, theirs: "\(task.title), on every page",
                                 mineCounts: true)
        let address = "git@example.org:ama/board.git"

        let sheets: [(String, SharingSheet)] = [
            ("choose", .share(project)),
            ("checking", .share(project, at: .checking(address))),
            ("explain", .share(project, at: .explain(address))),
            ("shared", .share(project, at: .shared)),
            ("invite", .invite(project, forMe: false, link: "mugen://join#made-up-for-this-picture-only-and-long-enough-to-be-cut")),
            ("let-in", .letIn(project, request)),
            ("join-paste", .join(link: "")),
            ("join-broken", .join(link: "mugen://join#broken")),
            ("joining", .joining("n2")),
            ("leave", .leave(project)),
            ("both", .both(task, clash)),
        ]
        model.sharing.pretend(projects: [shared(.upToDate, "Up to date."), joining], people: people, requests: [request],
                              clashes: [task.id: [clash]])
        for (name, sheet) in sheets {
            await captureSheets(window: window, output: output) {
                model.sharingSheet = sheet
            } dismiss: {
                model.sharingSheet = nil
            } name: { "share-\(name)-\($0)" }
        }
        await captureSheets(window: window, output: output) {
            model.showPeople(of: project)
        } dismiss: {
            model.projectBeingEdited = nil
        } name: { "share-people-\($0)" }

        // The page, the sidebar, and a work item two people changed.
        let states: [(String, SharedProject)] = [
            ("up-to-date", shared(.upToDate, "Up to date.")),
            ("waiting", shared(.waiting, "3 changes waiting.", waiting: 3)),
            ("asking", shared(.upToDate, "Up to date.", asking: 1)),
            ("attention", shared(.attention, "This computer may not write to the repository.")),
        ]
        for (name, state) in states {
            model.sharing.pretend(projects: [state, joining], people: people, requests: [], clashes: [task.id: [clash]])
            model.selectedTaskID = name == "up-to-date" ? task.id : nil
            for (mode, appearance) in modes {
                NSApp.appearance = NSAppearance(named: appearance)
                try? await Task.sleep(for: .milliseconds(700))
                capture(window, to: output.appending(path: "share-page-\(name)-\(mode).png"))
            }
        }

        model.sharing.pretend(projects: [shared(.upToDate, "Up to date.")], people: people)
        await captureNews(model: model, window: window, output: output, by: ben, and: kofi)
        await captureInbox(model: model, window: window, output: output, on: task, by: ben, to: me)

        // As it was, for the shots that follow.
        model.sharing.stopPretending()
        model.selectedTaskID = nil
        for member in model.people where member.state == .active { model.removePerson(member) }
        model.saveProfile(Profile(name: "", color: "", icon: ""))
        NSApp.appearance = nil
    }

    /// Comments and an Inbox made up here: saves `inbox-*.png` and `comments-*.png`, and an `INBOX` line checks ⌥⌘N,
    /// that an entry opens its item, and that "@" suggests someone.
    private static func captureInbox(
        model: AppModel, window: NSWindow, output: URL, on task: TaskItem, by ben: Member, to me: Member
    ) async {
        func shots(_ name: String) async {
            for (mode, appearance) in modes {
                NSApp.appearance = NSAppearance(named: appearance)
                try? await Task.sleep(for: .milliseconds(700))
                capture(window, to: output.appending(path: "\(name)-\(mode).png"))
            }
        }
        let now = Int64(Date.now.timeIntervalSince1970 * 1000), hour: Int64 = 3_600_000
        func comment(_ id: String, by member: Member, _ text: String, _ mentions: [String], _ ago: Int64, edited: Bool = false) -> Comment {
            Comment(id: id, taskId: task.id, memberId: member.id, who: member.name, text: text, mentions: mentions,
                    createdAt: now - ago * hour, editedAt: edited ? now : nil, isMine: member.id == me.id)
        }
        func entry(_ id: Int64, _ reason: InboxReason, _ what: String, _ short: String, _ ago: Int64, unread: Bool) -> InboxEntry {
            InboxEntry(id: id, reason: reason, what: what, who: ben.name, memberId: ben.id, projectId: task.projectId, taskId: task.id,
                       name: model.identifier(of: task), title: task.title, text: short, short: short, commentId: "", at: now - ago * hour,
                       unread: unread)
        }
        model.inbox.isPretending = true
        model.inbox.pretendedComments[task.id] = [
            comment("c1", by: me, "Which size do we draw first?", [], 5, edited: true),
            comment("c2", by: ben, "The **small** one, @\(me.name). See `sizes.md`:\n\n- phone\n- tablet", ["@\(me.name)"], 2),
        ]
        model.inbox.show(Inbox(entries: [
            entry(3, .assigned, "assigned this to you", "", 1, unread: true),
            entry(2, .mention, "mentioned you", "The small one, @\(me.name). See sizes.md: phone tablet", 2, unread: true),
            entry(1, .answer, "answered", "Sounds good to me", 30, unread: false),
        ], unread: 2, through: 3))
        press("n", [.command, .option])
        try? await Task.sleep(for: .milliseconds(500))
        let opened = model.destination == .inbox
        await shots("inbox")

        model.openNotice(task.id)
        model.inbox.isAskedForComments = true
        try? await Task.sleep(for: .milliseconds(1200))
        let shown = model.selectedTaskID == task.id && !model.inbox.isAskedForComments
        // ⇧⌘D, with a due date to follow.
        var due = task
        due.dueDate = Day.today
        model.save(due, from: task)
        try? await Task.sleep(for: .milliseconds(400))
        press("d", [.command, .shift])
        try? await Task.sleep(for: .milliseconds(400))
        let reminds = model.reminder(of: due) != nil
        if !reminds { failures += 1 }
        log("\(reminds ? "" : "FAIL ")REMIND ⇧⌘D set a reminder \(reminds)")
        await shots("comments")
        // Opened again, the panel starts at its top, where the "Remind me" row is.
        model.selectedTaskID = nil
        try? await Task.sleep(for: .milliseconds(400))
        model.selectedTaskID = task.id
        await shots("reminder")
        let attached = attachShared(to: task, in: model)
        await shots("attachments-shared")
        model.sharing.pretendedNotes = [:]
        for file in attached { model.removeAttachment(file) }
        model.openNotice(task.id)
        model.inbox.isAskedForComments = true
        try? await Task.sleep(for: .milliseconds(1200))
        var suggests = false
        if let composer = editors(in: window.contentView).last(where: \.isEditable) {
            window.makeFirstResponder(composer)
            composer.insertText("Fine by me, @be", replacementRange: composer.selectedRange())
            await shots("comments-typing")
            composer.doCommand(by: #selector(NSResponder.insertNewline(_:)))
            suggests = composer.string == "Fine by me, @\(ben.name) "
        }
        if !(opened && shown && suggests) { failures += 1 }
        log("\(opened && shown && suggests ? "" : "FAIL ")INBOX ⌥⌘N opened it \(opened), an entry opened its comments \(shown), @ found someone \(suggests)")
        model.inbox.drafts = [:]
        model.inbox.pretendedComments = [:]
        model.inbox.isPretending = false
        model.selectedTaskID = nil
        model.readInbox()
    }

    /// Files as they look in a shared project: here, on its way, too large, and a program from someone else.
    private static func attachShared(to task: TaskItem, in model: AppModel) -> [Attachment] {
        let said: [(String, String, Bool)] = [
            ("Launch plan.txt", "", true),
            ("Sizes.pdf", "On its way.", true),
            ("Walkthrough.mov", "Larger than 10 MB, so it isn't shared. Only on this computer.", true),
            ("Setup.command", "It can run as a program, so Mugen only shows it in its folder.", false),
        ]
        let source = FileManager.default.temporaryDirectory.appending(path: "mugen-shared-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: source) }
        guard (try? "The plan".write(to: source, atomically: true, encoding: .utf8)) != nil else { return [] }
        var files: [Attachment] = []
        for (name, note, opens) in said {
            guard let file = model.attachFile(at: source, to: task.id, filename: name) else { continue }
            if name == "Sizes.pdf", case .available(let url) = model.attachmentLocation(id: file.id) {
                try? FileManager.default.removeItem(at: url)
            }
            model.sharing.pretendedNotes[file.id] = AttachmentNote(id: file.id, note: note, opens: opens)
            files.append(file)
        }
        if files.count != said.count { failures += 1 }
        log("\(files.count == said.count ? "" : "FAIL ")SHARING attached \(files.count) files for the picture")
        return files
    }

    private static func editors(in view: NSView?) -> [MarkdownTextView] {
        guard let view else { return [] }
        return (view as? MarkdownTextView).map { [$0] } ?? view.subviews.flatMap { editors(in: $0) }
    }

    /// What others changed, made up from the items of the open board.
    private static func captureNews(model: AppModel, window: NSWindow, output: URL, by ben: Member, and kofi: Member) async {
        func shots(_ name: String) async {
            for (mode, appearance) in modes {
                NSApp.appearance = NSAppearance(named: appearance)
                try? await Task.sleep(for: .milliseconds(700))
                capture(window, to: output.appending(path: "news-\(name)-\(mode).png"))
            }
        }
        let now = Int64(Date.now.timeIntervalSince1970 * 1000), hour: Int64 = 3_600_000
        let said = ["finished it", "set the due date to Jan 4, 2027 and changed the notes", "added it", "moved it to In Progress"]
        let entries = zip(model.tasks.prefix(8), 0...).map { task, index in
            let who = index % 3 == 2 ? kofi : ben
            return NewsEntry(taskId: task.id, name: model.identifier(of: task), title: task.title, who: who.name, memberId: who.id,
                             what: said[index % said.count], at: now - Int64(index) * 7 * hour, isHere: index != 7)
        }
        model.news.isPretending = true
        model.news.show(News(summary: "Ben Osei finished 1 task and changed 2. Kofi added 1.", entries: Array(entries.prefix(4)), through: 1))
        model.news.show(Activity(entries: entries, before: 1))
        await shots("board")
        press("5", [.command])
        try? await Task.sleep(for: .milliseconds(400))
        let opened = model.projectTab == .activity
        await shots("activity")
        press("u", [.command, .option])
        try? await Task.sleep(for: .milliseconds(400))
        let read = model.news.news.entries.isEmpty
        await shots("read")
        if !(opened && read) { failures += 1 }
        log("\(opened && read ? "" : "FAIL ")NEWS ⌘5 opened Activity \(opened), ⌥⌘U marked the changes as read \(read)")
        model.news.isPretending = false
        model.projectTab = .workItems
        model.reloadNews()
    }
}
#endif
