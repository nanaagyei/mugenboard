use super::*;
use std::cell::Cell;

#[test]
fn private_bus() {
    if std::env::var_os("MUGEN_TEST_CHILD").is_none() {
        if std::process::Command::new("dbus-run-session").arg("--version").output().is_err() {
            return;
        }
        assert!(
            std::process::Command::new("dbus-run-session")
                .arg("--")
                .arg(std::env::current_exe().unwrap())
                .args(["--exact", "shortcuts::tests::private_bus"])
                .env("MUGEN_TEST_CHILD", "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    glib::MainContext::default().block_on(async {
        let messages = Rc::new(RefCell::new(String::new()));
        let hits = Rc::new(Cell::new(0));
        let start = || {
            let m = messages.clone();
            m.borrow_mut().clear();
            let h = hits.clone();
            Portal::start(move |s| *m.borrow_mut() = s, move |_| h.set(h.get() + 1))
        };
        let wait = |expected: &'static str| {
            let m = messages.clone();
            async move {
                for _ in 0..100 {
                    glib::timeout_future(std::time::Duration::from_millis(20)).await;
                    if m.borrow().contains(expected) {
                        return;
                    }
                }
                panic!("expected {expected}, got {}", m.borrow())
            }
        };
        let p = start();
        wait("keyboard settings").await;
        drop(p);
        let bus = gio::bus_get_future(gio::BusType::Session).await.unwrap();
        let cancel = Rc::new(Cell::new(true));
        let owner = fake(&bus, cancel.clone());
        let p = start();
        wait("cancelled").await;
        drop(p);
        cancel.set(false);
        let p = start();
        wait("Alt+Q").await;
        for _ in 0..2 {
            press(&bus)
        }
        glib::timeout_future(std::time::Duration::from_millis(100)).await;
        assert_eq!(hits.get(), 2);
        bus.emit_signal(
            None,
            PATH,
            GLOBAL,
            "ShortcutsChanged",
            Some(&(ObjectPath::try_from(SESSION).unwrap(), Vec::<(String, Map)>::new()).to_variant()),
        )
        .unwrap();
        wait("removed").await;
        press(&bus);
        gio::bus_unown_name(owner);
        wait("ended").await;
        assert_eq!(hits.get(), 2);
        let _owner = gio::bus_own_name_on_connection(&bus, NAME, gio::BusNameOwnerFlags::NONE, |_, _| {}, |_, _| {});
        wait("Alt+Q").await;
        bus.emit_signal(None, SESSION, "org.freedesktop.portal.Session", "Closed", Some(&(Map::new(),).to_variant()))
            .unwrap();
        wait("ended").await;
        drop(p);
    });
}
const SESSION: &str = "/test/session";
fn press(bus: &gio::DBusConnection) {
    bus.emit_signal(
        None,
        PATH,
        GLOBAL,
        "Activated",
        Some(&(ObjectPath::try_from(SESSION).unwrap(), ID, 0u64, Map::new()).to_variant()),
    )
    .unwrap();
}
fn fake(bus: &gio::DBusConnection, cancel: Rc<Cell<bool>>) -> gio::OwnerId {
    let xml = format!(
        r#"<node><interface name="{GLOBAL}"><property name="version" type="u" access="read"/><method name="CreateSession"><arg type="a{{sv}}"/><arg type="o" direction="out"/></method><method name="BindShortcuts"><arg type="o"/><arg type="a(sa{{sv}})"/><arg type="s"/><arg type="a{{sv}}"/><arg type="o" direction="out"/></method></interface></node>"#
    );
    let info = gio::DBusNodeInfo::for_xml(&xml).unwrap().lookup_interface(GLOBAL).unwrap();
    bus.register_object(PATH, &info)
        .property(|_, _, _, _, _| 1u32.to_variant())
        .method_call(move |bus, sender, _, _, method, args, inv| {
            let create = method == "CreateSession";
            let options = args.child_get::<Map>(if create { 0 } else { 3 });
            let path = request_path(sender.unwrap(), options["handle_token"].str().unwrap());
            inv.return_value(Some(&(ObjectPath::try_from(path.as_str()).unwrap(),).to_variant()));
            let mut result = Map::new();
            if create {
                result.insert("session_handle".into(), SESSION.to_variant());
            } else {
                let mut props = Map::new();
                props.insert("trigger_description".into(), "Alt+Q".to_variant());
                result.insert("shortcuts".into(), vec![(ID, props)].to_variant());
            }
            bus.emit_signal(
                sender,
                &path,
                "org.freedesktop.portal.Request",
                "Response",
                Some(&(u32::from(!create && cancel.get()), result).to_variant()),
            )
            .unwrap();
        })
        .build()
        .unwrap();
    gio::bus_own_name_on_connection(bus, NAME, gio::BusNameOwnerFlags::NONE, |_, _| {}, |_, _| {})
}
