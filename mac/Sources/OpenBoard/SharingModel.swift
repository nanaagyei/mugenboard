import Foundation
import Observation
import OpenBoardCore

/// Where a project is to be stored, as typed. Only a relay has a password.
struct SharePlace: Equatable {
    var address = ""
    var password: String?

    var isRelay: Bool { password != nil }
}

/// Where sharing a project stands, step by step.
enum ShareStep: Equatable {
    case choose
    /// With where it's stored, from here on.
    case checking(SharePlace), explain(SharePlace), sending(SharePlace)
    case shared
}

/// A sheet about sharing. One is open at a time (`AppModel.sharingSheet`).
enum SharingSheet: Identifiable {
    case share(Project, at: ShareStep = .choose, place: SharePlace = SharePlace())
    /// `link` when it was made already.
    case invite(Project, forMe: Bool, link: String? = nil)
    case letIn(Project, SharingRequest)
    /// Joining from this link, or by pasting one when it's empty.
    case join(link: String)
    /// A project this Mac asked to join, by its number.
    case joining(String)
    case leave(Project)
    case both(TaskItem, SharingClash)
    case guide

    var id: String {
        switch self {
        case .share(let project, _, _): "share-\(project.id)"
        case .invite(let project, let forMe, _): "invite-\(project.id)-\(forMe)"
        case .letIn(let project, let request): "let-in-\(project.id)-\(request.code)"
        case .join(let link): "join-\(link)"
        case .joining(let number): "joining-\(number)"
        case .leave(let project): "leave-\(project.id)"
        case .both(let task, let clash): "both-\(task.id)-\(clash.field)"
        case .guide: "guide"
        }
    }
}

/// Shared projects as the window shows them. The rules live in the core (`SharingHub`), which also syncs
/// them by itself while the app is open. What a person does with them is in `AppModel+Sharing.swift`.
@Observable
final class SharingModel {
    let hub: SharingHub
    /// Every shared project, and those this Mac asked to join.
    private(set) var projects: [SharedProject] = []
    /// Moves when someone asks to join, which the store doesn't know.
    private(set) var asked: UInt64 = 0
    /// What is on its way to the others, by project.
    var working: [String: String] = [:]

    init(store: ProjectStore, storePath: String) {
        hub = SharingHub(store: store, storePath: storePath)
    }

    var isOutOfDate: Bool { !isPretending && hub.generation() != asked }

    func reload() {
        if isPretending { return }
        let generation = hub.generation()
        let projects = (try? hub.projects()) ?? []
        // Set only what changed: the sidebar and the header read these.
        if projects != self.projects { self.projects = projects }
        if generation != asked { asked = generation }
    }

    func shared(_ projectID: String?) -> SharedProject? {
        guard let projectID else { return nil }
        return projects.first { $0.projectId == projectID }
    }

    /// Asked for, and not here yet.
    var joining: [SharedProject] {
        projects.filter { $0.projectId == nil }
    }

    func people(of projectID: String) -> SharingPeople? {
        #if TEST_TOOLS
        if isPretending { return pretendedPeople }
        #endif
        return (try? hub.people(projectId: projectID)) ?? nil
    }

    func requests(of projectID: String) -> [SharingRequest] {
        #if TEST_TOOLS
        if isPretending { return pretendedRequests }
        #endif
        _ = asked
        return (try? hub.requests(projectId: projectID)) ?? []
    }

    func clashes(of taskID: String) -> [SharingClash] {
        #if TEST_TOOLS
        if isPretending { return pretendedClashes[taskID] ?? [] }
        #endif
        return (try? hub.clashes(taskId: taskID)) ?? []
    }

    /// A relay needs nobody to be given access; a repository does.
    func isOnRelay(_ projectID: String) -> Bool {
        guard !isPretending else { return false }
        return (try? hub.place(projectId: projectID))??.isRelay ?? false
    }

    // MARK: Pictures

    #if TEST_TOOLS
    /// Snapshot runs show states made up here: no repository, and no keys in the Keychain.
    private(set) var isPretending = false
    private var pretendedPeople: SharingPeople?
    private var pretendedRequests: [SharingRequest] = []
    private var pretendedClashes: [String: [SharingClash]] = [:]

    func pretend(projects: [SharedProject], people: SharingPeople? = nil, requests: [SharingRequest] = [],
                 clashes: [String: [SharingClash]] = [:]) {
        isPretending = true
        self.projects = projects
        pretendedPeople = people
        pretendedRequests = requests
        pretendedClashes = clashes
    }

    func stopPretending() {
        isPretending = false
        pretendedPeople = nil
        pretendedRequests = []
        pretendedClashes = [:]
        reload()
    }
    #else
    var isPretending: Bool { false }
    #endif
}

extension SharedProject {
    /// A few words for how it is doing, where there is no room for its line. Empty when all is well.
    var words: String {
        if asking == 1 { return "1 asks to join" }
        if asking > 1 { return "\(asking) ask to join" }
        switch state {
        case .upToDate, .joining: return ""
        case .waiting where waiting == 0: return ""
        case .waiting where waiting == 1: return "1 change waiting"
        case .waiting: return "\(waiting) changes waiting"
        case .offline: return "Offline"
        case .attention: return "Needs attention"
        }
    }

    var displayName: String { name.isEmpty ? "A shared project" : name }
    var inviter: String { from.isEmpty ? "Someone" : from }
}

extension SharingState {
    var symbol: String {
        switch self {
        case .upToDate: "checkmark.circle"
        case .waiting, .joining: "clock"
        case .offline: "wifi.slash"
        case .attention: "exclamationmark.triangle.fill"
        }
    }
}

extension SharingPerson {
    /// "Owner, 2 computers", beside someone's name.
    var standing: String {
        switch (isOwner, computers) {
        case (true, ...1): "Owner"
        case (true, _): "Owner, \(computers) computers"
        case (false, ...1): "Joined"
        case (false, _): "\(computers) computers"
        }
    }
}

extension SharingRequest {
    var displayName: String { name.isEmpty ? "Someone" : name }
    /// Whether it can be answered, or needs a new invitation.
    var canLetIn: Bool { !contested && !expired }

    var line: String {
        if contested { return "Two computers ask with one invitation, so someone else has the link. Cancel it and send a new one." }
        if expired { return "\(displayName) asks to join, but the invitation has ended. Send a new one." }
        return "\(displayName) asks to join. Compare the code first."
    }
}

/// What a person is asked before leaving, which depends on who else is there.
struct LeaveQuestion: Equatable {
    var title: String
    var detail: String
    /// The button that keeps the project here, and the one that takes it off this Mac. Neither when it
    /// can't be left yet.
    var keep: String?
    var remove: String?
    /// The others aren't told: this Mac is out already, or they can't be reached.
    var onlyHere = false

    init(project: String, people: SharingPeople, isOut: Bool, isOnRelay: Bool = false) {
        let others = people.people.filter { !$0.isMe }
        let iOwn = people.people.contains { $0.isMe && $0.isOwner }
        if isOut {
            title = "Stop Sharing \(project)?"
            detail = "You’re no longer in this project, so nothing new arrives. Keep what’s here as a project of your own, or remove it from this Mac."
            keep = "Keep a Copy"
            remove = "Remove from This Mac"
            onlyHere = true
        } else if others.isEmpty {
            title = "Stop Sharing \(project)?"
            detail = "Nobody else is in it. The project stays on this Mac as your own, and "
                + (isOnRelay ? "is removed from the relay." : "what’s in the repository stays there until you delete it.")
            keep = "Stop Sharing"
        } else if iOwn, !others.contains(where: \.isOwner) {
            title = "You Are the Only Owner"
            detail = "Make someone else an owner under People first, so they can go on."
        } else {
            title = "Leave \(project)?"
            detail = "The others hear that you left, and nothing new arrives here. Keep a private copy, or remove the project from this Mac. Coming back takes a new invitation."
            keep = "Leave and Keep a Copy"
            remove = "Leave and Remove"
        }
    }

    /// Asked when telling the others failed.
    init(couldNotTell problem: String) {
        title = "The Others Couldn’t Be Told"
        detail = "\(problem)\n\nYou can stop sharing on this Mac only. The others still see you as part of the project."
        keep = "Stop Here and Keep a Copy"
        remove = "Stop Here and Remove"
        onlyHere = true
    }
}
