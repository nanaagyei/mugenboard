import Foundation
import OpenBoardCore

/// What others changed, and the Activity page. `NewsViews.swift` shows it.
extension AppModel {
    /// Activity is for projects with others in them.
    func hasActivity(_ project: Project?) -> Bool {
        guard let project else { return false }
        return isShared(project) || (project.id == selectedProject?.id && !news.news.entries.isEmpty)
    }

    func reloadNews() {
        guard !news.isPretending else { return }
        let id = selectedProject?.id
        news.show(id.flatMap { id in attempt { try store.news(projectId: id) } } ?? NewsModel.nothing)
        if inbox.isInFront { lookAtSelected() }
        reloadActivity()
    }

    func reloadActivity() {
        guard !news.isPretending else { return }
        guard projectTab == .activity, let id = selectedProject?.id else { return news.show(nil as Activity?) }
        news.show(attempt { try store.activity(projectId: id, memberId: news.person, before: nil, limit: news.limit) })
    }

    /// The item that is open is being looked at, so what changed in it isn't news any more.
    func lookAtSelected() {
        guard !news.isPretending, !inbox.isPretending, let taskID = selectedTaskID else { return }
        let isInInbox = inbox.hasUnread(on: taskID)
        guard isInInbox || news.told[taskID] != nil else { return }
        attempt { try store.seeTask(taskId: taskID) }
        if isInInbox { readInbox() }
        guard let id = selectedProject?.id else { return }
        if let rest = attempt({ try store.news(projectId: id) }) { news.show(rest) }
    }

    func markNewsRead() {
        guard let id = selectedProject?.id, !news.news.entries.isEmpty else { return }
        if news.isPretending { return news.show(NewsModel.nothing) }
        attempt { try store.seeNews(projectId: id, through: news.news.through) }
        reloadNews()
    }

    func showActivity(of project: Project) {
        guard hasActivity(project) else { return }
        destination = .project(project.id)
        projectTab = .activity
    }

    func showActivity(by person: String?) {
        news.startOver()
        news.person = person
        reloadActivity()
    }

    func showEarlierActivity() {
        news.limit += NewsModel.part
        reloadActivity()
    }

    func open(_ entry: NewsEntry) {
        if let task = tasks.first(where: { $0.id == entry.taskId }) { open(task) }
    }
}
