#if TEST_TOOLS
import AppKit
import OpenBoardCore

/// People in snapshot runs: `people-*.png` show a board, the task panel, the new item sheet, Project
/// Settings, and Home with three people, and `PEOPLE` lines check ⇧⌘M. It puts the store back after.
extension SnapshotRunner {
    static func capturePeople(model: AppModel, window: NSWindow, output: URL) async {
        guard let project = model.projects.first else { return }
        model.destination = .project(project.id)
        model.projectTab = .workItems
        let tasks = model.tasks.filter { $0.status != .done }
        guard tasks.count >= 4 else { return }

        // One person: ⇧⌘M asks for a name, and nothing about people shows.
        let quiet = !model.showsPeople(inProject: project.id)
        model.selectedTaskID = tasks[0].id
        try? await Task.sleep(for: .milliseconds(400))
        press("m", [.command, .shift])
        try? await Task.sleep(for: .milliseconds(700))
        let asked = model.taskWaitingForName?.id == tasks[0].id
        model.taskWaitingForName = nil
        try? await Task.sleep(for: .milliseconds(400))

        model.saveProfile(Profile(name: "Ama Mensah", color: "teal", icon: "🌍"))
        model.addPerson(named: "Ben Osei", to: project)
        model.addPerson(named: "Kofi", to: project)
        press("m", [.command, .shift])
        try? await Task.sleep(for: .milliseconds(500))
        let assigned = model.tasks.first { $0.id == tasks[0].id }.map(model.isMine) ?? false
        let isGood = quiet && asked && assigned
        if !isGood { failures += 1 }
        log("\(isGood ? "" : "FAIL ")PEOPLE quiet with one person \(quiet), ⇧⌘M asked for a name \(asked), then assigned \(assigned)")

        let others = model.people(inProject: project.id).filter { !$0.isMe }
        for (task, member) in zip(tasks.dropFirst(), others) { model.assign(task, to: member.id) }
        for (mode, appearance) in modes {
            NSApp.appearance = NSAppearance(named: appearance)
            model.destination = .project(project.id)
            model.selectedTaskID = tasks[0].id
            try? await Task.sleep(for: .milliseconds(700))
            capture(window, to: output.appending(path: "people-board-\(mode).png"))
            model.destination = .home
            model.homeFilter.onlyMine = true
            try? await Task.sleep(for: .milliseconds(700))
            capture(window, to: output.appending(path: "people-home-\(mode).png"))
            model.homeFilter = HomeFilter()
        }
        model.destination = .project(project.id)
        await captureSheets(window: window, output: output) {
            model.projectBeingEdited = project
        } dismiss: {
            model.projectBeingEdited = nil
        } name: { "people-project-settings-\($0)" }
        await captureSheets(window: window, output: output) {
            model.beginNewTask()
        } dismiss: {
            model.taskDraft = nil
        } name: { "people-new-item-\($0)" }

        // As it was, for the shots that follow.
        for task in tasks { model.assign(model.tasks.first { $0.id == task.id } ?? task, to: nil) }
        model.saveProfile(Profile(name: "", color: "", icon: ""))
        for member in model.people where member.state == .active { model.removePerson(member) }
        model.selectedTaskID = nil
        NSApp.appearance = nil
    }
}
#endif
