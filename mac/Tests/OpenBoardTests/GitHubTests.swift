import OpenBoardCore
import XCTest
@testable import OpenBoard

final class GitHubTests: XCTestCase {
    @MainActor func testAProblemLosesWhatIsForTheCommandAndNamesTheWayOut() {
        let signedOut = explainGithubProblem(message: "GitHub isn't connected. Run `mugen github login` first.")
        XCTAssertEqual(signedOut.message, "GitHub isn't connected.")
        XCTAssertTrue(signedOut.needsSignIn)
        XCTAssertFalse(signedOut.needsAccess)
    }

    @MainActor func testAnImportTakesTheTickedIssuesWithTheChosenLabel() {
        let issues = [
            GitHubIssue(number: 1, title: "Header", labels: ["bug", "Design"], people: []),
            GitHubIssue(number: 2, title: "Footer", labels: ["docs"], people: []),
            GitHubIssue(number: 3, title: "Menu", labels: ["bug"], people: []),
        ]
        XCTAssertEqual(IssueChoice.labels(of: issues), ["bug", "Design", "docs"])
        var choice = IssueChoice()
        XCTAssertEqual(choice.chosen(issues).map(\.number), [1, 2, 3])
        choice.skipped = [2]
        choice.label = "bug"
        XCTAssertEqual(choice.chosen(issues).map(\.number), [1, 3])
        choice.setAll(false, of: issues)
        XCTAssertTrue(choice.chosen(issues).isEmpty)
        choice.label = nil
        XCTAssertTrue(choice.chosen(issues).isEmpty, "the unticked one stays unticked")
        choice.setAll(true, of: issues)
        XCTAssertEqual(choice.chosen(issues).count, 3)
    }

    @MainActor func testAChipShowsTheIssueAndHowFarItsPullRequestIs() {
        let pull = GitHubPull(number: 9, title: "Fix", url: "", state: .changesRequested)
        func item(_ issue: String, _ pull: GitHubPull?, people: [String] = [], isMine: Bool = false) -> GitHubTask {
            GitHubTask(issue: issue, issueUrl: "", isDisconnected: false, pull: pull, branch: "fix/1", folder: "",
                       people: people, isMine: isMine, isHeld: false, hasOwnWords: false)
        }
        XCTAssertEqual(item("#24", nil).chip, "#24")
        XCTAssertEqual(item("#24", pull).chip, "#24 · Changes requested")
        XCTAssertEqual(item("", pull).chip, "#9 · Changes requested")
        XCTAssertNil(item("", nil).chip, "a branch alone has no chip")
        XCTAssertNil(item("#24", nil).peopleChip(showsMe: false))
        XCTAssertEqual(item("#24", nil, people: ["kofi"]).peopleChip(showsMe: true), "@kofi")
        XCTAssertEqual(item("#24", nil, people: ["efua", "ama"], isMine: true).peopleChip(showsMe: false), "@efua +1")
        XCTAssertEqual(item("#24", nil, people: ["efua", "ama"], isMine: true).peopleChip(showsMe: true), "@efua")
        XCTAssertNil(item("#24", nil, people: ["ama"], isMine: true).peopleChip(showsMe: true), "the card shows their picture")
    }

    @MainActor func testTheBoardReadsTheIssueOfATaskAndSwapsItsSheets() throws {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "GitHub Test")
        let suite = "Mugen-tests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let todo = try XCTUnwrap(store.lanes(projectId: project.id).first { $0.status == .todo })
        let task = try store.createTask(laneId: todo.id, title: "Header", atTop: false)
        _ = try store.connectTask(taskId: task.id, connector: "github", outsideId: "acme/web#24",
                                  url: "https://github.com/acme/web/issues/24")
        let model = AppModel(store: store, storePath: ":memory:", defaults: defaults)
        model.destination = .project(project.id)
        XCTAssertEqual(model.gitHub.tasks[task.id]?.issue, "#24")
        XCTAssertFalse(model.canCreateGitHubIssue(task), "no repository, and it has an issue")
        XCTAssertFalse(model.canStartWork(task), "no local folder")
        XCTAssertFalse(model.canSyncGitHub(project))

        model.showGitHub(for: project)
        model.taskStartingWork = task
        XCTAssertNil(model.gitHubProject)
        model.beginNewTask()
        XCTAssertNil(model.taskStartingWork)
    }
}
