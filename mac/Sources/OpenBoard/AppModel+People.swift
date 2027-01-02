import OpenBoardCore
import Foundation

/// Who is in a project, who a work item is assigned to, and the person at this Mac.
extension AppModel {
    /// Everyone still in a project. The person at this Mac comes with their own name and picture.
    func people(inProject projectID: String) -> [Member] {
        people.filter { $0.projectId == projectID && $0.state == .active }
    }

    func assignee(of task: TaskItem) -> Member? {
        task.assigneeId.flatMap { id in people.first { $0.id == id } }
    }

    /// Whether a project has anyone to tell apart. One person's board shows nothing about people.
    func showsPeople(inProject projectID: String) -> Bool {
        people(inProject: projectID).count > 1 || tasks.contains {
            $0.projectId == projectID && ($0.assigneeId != nil || gitHub.tasks[$0.id]?.people.isEmpty == false)
        }
    }

    /// The members this person is, one in each project.
    var myMemberIDs: Set<String> {
        Set(people.filter(\.isMe).map(\.id))
    }

    func isMine(_ task: TaskItem) -> Bool {
        task.assigneeId.map(myMemberIDs.contains) ?? false
    }

    /// Who a new work item goes to while the board shows one person's items.
    var filteredAssignee: String? {
        guard personFilter.count == 1, let id = personFilter.first, !id.isEmpty else { return nil }
        return id
    }

    func assign(_ task: TaskItem, to memberID: String?) {
        guard task.assigneeId != memberID else { return }
        if let memberID, myMemberIDs.contains(memberID) { return assignToMe(task) }
        attempt { try store.setAssignee(taskId: task.id, memberId: memberID) }
        reloadTasks()
        tellGitHub(about: task)
    }

    /// Asks for their name first when it isn't set yet.
    func assignToMe(_ task: TaskItem) {
        guard !profile.name.isEmpty else {
            taskWaitingForName = task
            return
        }
        take(task, join: false)
    }

    /// The answer to that question.
    func setName(_ name: String, thenAssign task: TaskItem) {
        guard attempt({ try store.setProfile(profile: Profile(name: name, color: "", icon: "")) }) != nil else { return }
        reloadPeople()
        assignToMe(task)
    }

    func saveProfile(_ profile: Profile) {
        attempt { try store.setProfile(profile: profile) }
        reloadTasks()
    }

    @discardableResult
    func addPerson(named name: String, to project: Project) -> Bool {
        let added = attempt { try store.addMember(projectId: project.id, name: name) }
        reloadPeople()
        return added != nil
    }

    func updatePerson(_ member: Member) {
        attempt { try store.updateMember(member: member) }
        reloadPeople()
    }

    /// Their name stays in History; their open work items become unassigned.
    func removePerson(_ member: Member) {
        attempt { try store.removeMember(id: member.id) }
        reloadTasks()
    }

    func returnPerson(_ member: Member) {
        attempt { try store.returnMember(id: member.id) }
        reloadTasks()
    }

    func setThisIsMe(_ member: Member) {
        attempt { try store.setMe(memberId: member.id) }
        reloadTasks()
    }
}
