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
        let declined = Rc::new(Cell::new(0));
        // As the app does: whoever holds it lets go of it right there when the person says no.
        let held: Rc<RefCell<Option<Rc<Portal>>>> = Rc::default();
        let start = || {
            let m = messages.clone();
            m.borrow_mut().clear();
            let (said, h, d, own) = (m.clone(), hits.clone(), declined.clone(), held.clone());
            held.replace(Some(Portal::start(
                move |s| *m.borrow_mut() = s,
                move |_| h.set(h.get() + 1),
                move |s| {
                    d.set(d.get() + 1);
                    own.take();
                    *said.borrow_mut() = s.into()
                },
            )));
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
        start();
        wait("keyboard settings").await;
        held.take();
        let bus = gio::bus_get_future(gio::BusType::Session).await.unwrap();
        assert_eq!(declined.get(), 0, "a desktop without shortcuts isn't a no from the person");
        let answer = Rc::new(Cell::new(Answer::Cancel));
        let owner = fake(&bus, answer.clone());
        start();
        wait("You cancelled it").await;
        assert_eq!(declined.get(), 1);
        answer.set(Answer::Nothing);
        start();
        wait("gave no shortcut").await;
        assert_eq!(declined.get(), 2);
        answer.set(Answer::Fail);
        start();
        wait("refused").await;
        held.take();
        answer.set(Answer::Keys);
        start();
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
        assert_eq!(declined.get(), 2, "a removed shortcut, a restart, and an ended session leave it on");
        held.take();
    });
}
/// What the pretend desktop answers when it's asked for keys.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Keys,
    Cancel,
    Fail,
    Nothing,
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
fn fake(bus: &gio::DBusConnection, answer: Rc<Cell<Answer>>) -> gio::OwnerId {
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
            } else if answer.get() == Answer::Nothing {
                result.insert("shortcuts".into(), Vec::<(String, Map)>::new().to_variant());
            } else {
                let mut props = Map::new();
                props.insert("trigger_description".into(), "Alt+Q".to_variant());
                result.insert("shortcuts".into(), vec![(ID, props)].to_variant());
            }
            let code = match answer.get() {
                Answer::Cancel if !create => 1u32,
                Answer::Fail if !create => 2,
                _ => 0,
            };
            bus.emit_signal(
                sender,
                &path,
                "org.freedesktop.portal.Request",
                "Response",
                Some(&(code, result).to_variant()),
            )
            .unwrap();
        })
        .build()
        .unwrap();
    gio::bus_own_name_on_connection(bus, NAME, gio::BusNameOwnerFlags::NONE, |_, _| {}, |_, _| {})
}
