import OpenBoardCore
import SwiftUI

struct ProviderSettings: View {
    let store: ProjectStore
    @ViewState private var providers: [AiProvider] = []
    @ViewState private var choice = "Anthropic"
    @ViewState private var address = ""
    @ViewState private var key = ""
    @ViewState private var models: [String] = []
    @ViewState private var selected = ""
    @ViewState private var message = ""
    @ViewState private var busy = false

    var body: some View {
        Section {
            ForEach(providers, id: \.id) { row in
                HStack {
                    if row.active { Image(systemName: "checkmark") }
                    Text("\(row.name) · \(row.model)")
                    Spacer()
                    if !row.active {
                        Button("Use") { select(row.id, remove: false) }
                    }
                    Button("Remove") { select(row.id, remove: true) }
                }
            }
            Picker("Provider", selection: $choice) {
                ForEach(["Anthropic", "OpenAI", "Google", "OpenRouter", "Custom"], id: \.self) { Text($0) }
            }
            .settingAnchor(.providers)
            .onChange(of: choice) { clearKey() }
            if choice == "Custom" {
                TextField("OpenAI-compatible API base URL, including /v1", text: $address)
                    .onChange(of: address) { clearKey() }
                Text("HTTP is unencrypted. Use it only on this Mac or a trusted private network.")
                    .foregroundStyle(.secondary)
            }
            SecureField("API key (optional on local servers)", text: $key)
                .onChange(of: key) { models = [] }
            HStack {
                Button("Test") { request(add: false) }
                if busy { ProgressView().controlSize(.small) }
                if !models.isEmpty {
                    Picker("Model", selection: $selected) {
                        ForEach(models, id: \.self) { Text($0) }
                    }
                    Button("Save and Use") { request(add: true) }
                }
            }
            if !message.isEmpty { Text(message).foregroundStyle(.secondary) }
        } header: {
            Text(SettingEntry.providers.title)
        } footer: {
            Text("For planning helpers on this Mac. Test requests the model list only.")
        }
        .disabled(busy)
        .onAppear { reload() }
    }

    private func clearKey() {
        key = ""
        models = []
    }

    private func reload() {
        do { providers = try store.aiProviders() } catch { message = error.userMessage }
    }

    private func select(_ id: String, remove: Bool) {
        busy = true
        message = ""
        Task {
            defer { busy = false }
            do {
                try await Task.detached { [store] in try store.aiSelect(id: id, remove: remove) }.value
                reload()
            } catch {
                message = error.userMessage
            }
        }
    }

    private func request(add: Bool) {
        let name = choice == "Custom" ? address : choice
        let secret = key
        let model = selected
        busy = true
        message = ""
        Task {
            defer { busy = false }
            do {
                if add {
                    _ = try await Task.detached { [store] in
                        try store.aiAdd(name: name, key: secret, model: model)
                    }.value
                    clearKey()
                    reload()
                } else {
                    models = []
                    models = try await Task.detached { [store] in try store.aiTest(name: name, key: secret) }.value
                    selected = models.first ?? ""
                }
            } catch {
                message = error.userMessage
            }
        }
    }
}
