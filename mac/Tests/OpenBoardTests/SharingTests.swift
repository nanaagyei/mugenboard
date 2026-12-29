import OpenBoardCore
import XCTest
@testable import OpenBoard

final class SharingTests: XCTestCase {
    @MainActor private func makeModel() throws -> (AppModel, Project) {
        let store = try ProjectStore.open(path: ":memory:")
        let project = try store.createProject(name: "Website")
        let suite = "Mugen-sharing-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        addTeardownBlock { UserDefaults.standard.removePersistentDomain(forName: suite) }
        return (AppModel(store: store, storePath: ":memory:", defaults: defaults), project)
    }

    private func shared(_ state: SharingState, waiting: UInt32 = 0, asking: UInt32 = 0) -> SharedProject {
        SharedProject(number: "n", projectId: "p", name: "", from: "", code: "", state: state, line: "", waiting: waiting,
                      people: [], isOut: false, isOwner: true, asking: asking)
    }

    @MainActor func testASharedProjectOnlySpeaksUpWhenThereIsSomethingToSay() {
        XCTAssertEqual(shared(.upToDate).words, "")
        XCTAssertEqual(shared(.waiting).words, "")
        XCTAssertEqual(shared(.waiting, waiting: 1).words, "1 change waiting")
        XCTAssertEqual(shared(.waiting, waiting: 3).words, "3 changes waiting")
        XCTAssertEqual(shared(.offline, waiting: 3).words, "Offline")
        XCTAssertEqual(shared(.attention).words, "Needs attention")
        XCTAssertEqual(shared(.upToDate, asking: 2).words, "2 ask to join")
    }

    @MainActor func testWhatIsAskedBeforeLeaving() {
        func person(_ id: String, me: Bool = false, owner: Bool = false) -> SharingPerson {
            SharingPerson(id: id, isMe: me, isOwner: owner, computers: 1)
        }
        func question(_ people: [SharingPerson], isOut: Bool = false) -> LeaveQuestion {
            LeaveQuestion(project: "Website", people: SharingPeople(people: people, invitations: []), isOut: isOut)
        }
        let alone = question([person("a", me: true, owner: true)])
        XCTAssertEqual(alone.keep, "Stop Sharing")
        XCTAssertNil(alone.remove)
        XCTAssertTrue(alone.detail.contains("repository"))
        let onRelay = LeaveQuestion(
            project: "Website", people: SharingPeople(people: [person("a", me: true, owner: true)], invitations: []),
            isOut: false, isOnRelay: true)
        XCTAssertTrue(onRelay.detail.hasSuffix("removed from the relay."))
        // The only owner can't leave the others without one.
        let owner = question([person("a", me: true, owner: true), person("b")])
        XCTAssertNil(owner.keep)
        XCTAssertNil(owner.remove)
        let member = question([person("a", me: true), person("b", owner: true)])
        XCTAssertEqual(member.keep, "Leave and Keep a Copy")
        XCTAssertFalse(member.onlyHere)
        let removed = question([person("b", owner: true)], isOut: true)
        XCTAssertTrue(removed.onlyHere)
        XCTAssertEqual(removed.remove, "Remove from This Mac")
    }

    @MainActor func testOpeningALinkOnlyShowsIt() throws {
        let (model, project) = try makeModel()
        model.projectPendingDeletion = project
        model.openLink(try XCTUnwrap(URL(string: "https://example.org/join")))
        XCTAssertNil(model.sharingSheet)
        model.openLink(try XCTUnwrap(URL(string: "mugen://join#abc_-1")))
        guard case .join(let link) = model.sharingSheet else { return XCTFail("The invitation isn't shown") }
        XCTAssertEqual(link, "mugen://join#abc_-1")
        // One thing open at a time, and nothing was joined.
        XCTAssertNil(model.projectPendingDeletion)
        XCTAssertTrue(model.isPresentingSomething)
        XCTAssertTrue(model.sharing.projects.isEmpty)
    }

    @MainActor func testAPrivateProjectShowsNothingAboutSharing() throws {
        let (model, project) = try makeModel()
        XCTAssertFalse(model.isShared(project))
        XCTAssertFalse(model.canInvite(to: project))
        XCTAssertFalse(model.canSyncShared(project))
        XCTAssertNil(model.sharingPeople(of: project))
        model.requestDelete(project)
        XCTAssertEqual(model.projectPendingDeletion?.id, project.id)
        model.showSharing(of: project)
        guard case .share(let shown, .choose, _) = model.sharingSheet else { return XCTFail("Share Project isn't open") }
        XCTAssertEqual(shown.id, project.id)
        XCTAssertEqual(model.problemSaving(name: "  "), "Enter your name first.")
        XCTAssertNil(model.problemSaving(name: "Ama"))
        XCTAssertEqual(model.profile.name, "Ama")
    }
}
