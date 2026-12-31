//! A private bus peer lets Mugen identify itself before GTK makes any portal calls on it.
//! Closing that peer retires all its requests and sessions together.
use glib::{Variant, variant::ObjectPath};
use gtk4::{gio, glib, prelude::*};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
#[cfg(test)]
mod tests;
type Map = HashMap<String, Variant>;
const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const GLOBAL: &str = "org.freedesktop.portal.GlobalShortcuts";
const ID: &str = "quick-add";
const UNAVAILABLE: &str = "This desktop can’t set a shortcut here. In its keyboard settings, add a custom shortcut for mugen quick \"Task #KEY\". Replace Task and #KEY with your title and project.";
const ENDED: &str = "The shortcut session ended. Turn it off and on to try again.";
#[derive(Default)]
struct State {
    pending: String,
    session: String,
    active: bool,
}
pub struct Portal {
    generation: std::cell::Cell<u64>,
    lost: std::cell::Cell<bool>,
    subs: RefCell<Vec<gio::SignalSubscription>>,
    bus: RefCell<Option<gio::DBusConnection>>,
    state: RefCell<State>,
    status: Box<dyn Fn(String)>,
    show: Box<dyn Fn(Option<String>)>,
    /// The person said no when the desktop asked, with the words for it. Whoever holds this turns it off, or
    /// the desktop would ask again at every start.
    declined: Box<dyn Fn(&'static str)>,
}
impl Drop for Portal {
    fn drop(&mut self) {
        if let Some(bus) = self.bus.take() {
            bus.close(gio::Cancellable::NONE, |_| {});
        }
    }
}
fn request_path(sender: &str, token: &str) -> String {
    format!("{PATH}/request/{}/{token}", sender.trim_start_matches(':').replace('.', "_"))
}
/// What the desktop says about the Quick Add shortcut, when it's in its list.
fn quick_add(list: Option<&Variant>) -> Option<Map> {
    list.and_then(Variant::get::<Vec<(String, Map)>>)?.into_iter().find(|(id, _)| id == ID).map(|(_, props)| props)
}
impl Portal {
    pub fn start(
        status: impl Fn(String) + 'static,
        show: impl Fn(Option<String>) + 'static,
        declined: impl Fn(&'static str) + 'static,
    ) -> Rc<Self> {
        let p = Rc::new(Self {
            generation: Default::default(),
            lost: Default::default(),
            subs: Default::default(),
            bus: Default::default(),
            state: Default::default(),
            status: Box::new(status),
            show: Box::new(show),
            declined: Box::new(declined),
        });
        let weak = Rc::downgrade(&p);
        glib::spawn_future_local(async move {
            let flags =
                gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
            let address = std::env::var("DBUS_SESSION_BUS_ADDRESS")
                .unwrap_or_else(|_| format!("unix:path={}/bus", glib::user_runtime_dir().display()));
            let result = gio::DBusConnection::for_address_future(&address, flags, None).await;
            let Some(p) = weak.upgrade() else { return };
            let Ok(bus) = result else { return (p.status)(UNAVAILABLE.into()) };
            p.bus.replace(Some(bus.clone()));
            p.listen(&bus);
            p.register(&bus);
        });
        p
    }
    fn listen(self: &Rc<Self>, bus: &gio::DBusConnection) {
        let weak = Rc::downgrade(self);
        let sub = bus.subscribe_to_signal(Some(NAME), None, None, None, None, gio::DBusSignalFlags::NONE, move |sig| {
            if let Some(p) = weak.upgrade() {
                p.signal(sig)
            }
        });
        self.subs.borrow_mut().push(sub);
        let weak = Rc::downgrade(self);
        let sub = bus.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            Some(NAME),
            gio::DBusSignalFlags::NONE,
            move |sig| {
                if let Some(p) = weak.upgrade()
                    && let Some((_, old, new)) = sig.parameters.get::<(String, String, String)>()
                {
                    if !old.is_empty() {
                        p.generation.set(p.generation.get() + 1);
                        p.fail(ENDED);
                        p.lost.set(true)
                    }
                    if !new.is_empty() && p.lost.replace(false) {
                        p.register(sig.connection)
                    }
                }
            },
        );
        self.subs.borrow_mut().push(sub);
    }
    fn register(self: &Rc<Self>, bus: &gio::DBusConnection) {
        let generation = self.generation.get();
        let weak = Rc::downgrade(self);
        let bus = bus.clone();
        glib::spawn_future_local(async move {
            let call = |iface, method, args: Variant| {
                bus.call_future(Some(NAME), PATH, iface, method, Some(&args), None, gio::DBusCallFlags::NONE, 5000)
            };
            // Older portals don't have Registry.
            let _ = call(
                "org.freedesktop.host.portal.Registry",
                "Register",
                ("io.github.nanaagyei.Mugen", Map::new()).to_variant(),
            )
            .await;
            if weak.upgrade().is_none_or(|p| p.generation.get() != generation) {
                return;
            }
            let version = call("org.freedesktop.DBus.Properties", "Get", (GLOBAL, "version").to_variant()).await;
            let Some(p) = weak.upgrade() else { return };
            if p.generation.get() != generation {
                return;
            }
            if version.ok().and_then(|v| v.get::<(Variant,)>()).and_then(|v| v.0.get::<u32>()).unwrap_or_default() < 1 {
                return (p.status)(UNAVAILABLE.into());
            }
            p.request(&bus, None);
        });
    }
    fn request(self: &Rc<Self>, bus: &gio::DBusConnection, session: Option<ObjectPath>) {
        let mut opts = Map::new();
        let token = format!("mugen{}", glib::uuid_string_random().replace('-', ""));
        opts.insert("handle_token".into(), token.to_variant());
        let (method, args) = if let Some(path) = session {
            let mut props = Map::new();
            props.insert("description".into(), "Quick Add".to_variant());
            props.insert("preferred_trigger".into(), "CTRL+SHIFT+space".to_variant());
            ("BindShortcuts", (path, vec![(ID, props)], "", opts).to_variant())
        } else {
            opts.insert("session_handle_token".into(), token.to_variant());
            ("CreateSession", (opts,).to_variant())
        };
        let path = request_path(&bus.unique_name().unwrap(), &token);
        self.state.borrow_mut().pending = path.clone();
        let weak = Rc::downgrade(self);
        bus.call(
            Some(NAME),
            PATH,
            GLOBAL,
            method,
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            10000,
            gio::Cancellable::NONE,
            move |reply| {
                if let Some(p) = weak.upgrade()
                    && p.state.borrow().pending == path
                {
                    if let Some((actual,)) = reply.ok().and_then(|v| v.get::<(ObjectPath,)>()) {
                        p.state.borrow_mut().pending = actual.to_string()
                    } else {
                        p.fail("The desktop refused the shortcut.")
                    }
                }
            },
        );
    }
    fn fail(&self, msg: &str) {
        self.state.take();
        (self.status)(msg.into())
    }
    fn decline(&self, msg: &'static str) {
        self.state.take();
        (self.declined)(msg)
    }
    fn signal(self: &Rc<Self>, sig: gio::DBusSignalRef) {
        let args = sig.parameters;
        let mut s = self.state.borrow_mut();
        match (sig.interface_name, sig.signal_name) {
            ("org.freedesktop.portal.Request", "Response") if sig.object_path == s.pending => {
                s.pending.clear();
                let create = s.session.is_empty();
                drop(s);
                let Some((code, result)) = args.get::<(u32, Map)>() else { return self.fail(ENDED) };
                if code == 1 {
                    return self.decline("You cancelled it, so it’s off.");
                }
                if code != 0 {
                    return self.fail("The desktop refused the shortcut.");
                }
                if create {
                    let Some(path) =
                        result.get("session_handle").and_then(Variant::str).and_then(|v| ObjectPath::try_from(v).ok())
                    else {
                        return self.fail(ENDED);
                    };
                    self.state.borrow_mut().session = path.to_string();
                    self.request(sig.connection, Some(path))
                } else {
                    let list = result.get("shortcuts");
                    if quick_add(list).is_none() {
                        return self.decline("The desktop gave no shortcut, so it’s off.");
                    }
                    self.bound(list)
                }
            }
            ("org.freedesktop.portal.Session", "Closed") if sig.object_path == s.session => {
                drop(s);
                self.fail(ENDED)
            }
            (GLOBAL, _)
                if sig.object_path == PATH
                    && args.n_children() > 0
                    && args.child_value(0).str() == Some(&s.session) =>
            {
                match sig.signal_name {
                    "Activated" if s.active => {
                        if let Some((_, id, _, opts)) = args.get::<(ObjectPath, String, u64, Map)>()
                            && id == ID
                        {
                            drop(s);
                            (self.show)(opts.get("activation_token").and_then(Variant::str).map(str::to_owned))
                        }
                    }
                    "ShortcutsChanged" if args.n_children() == 2 && s.pending.is_empty() => {
                        drop(s);
                        self.bound(Some(&args.child_value(1)))
                    }
                    _ => (),
                }
            }
            _ => (),
        }
    }
    fn bound(&self, list: Option<&Variant>) {
        let props = quick_add(list);
        let mut s = self.state.borrow_mut();
        let old = s.active;
        s.active = props.is_some();
        let text = match props {
            Some(map) => map
                .get("trigger_description")
                .and_then(Variant::str)
                .unwrap_or("Shortcut set by your desktop.")
                .to_owned(),
            None if old => "The desktop removed the shortcut.".into(),
            None => "The desktop refused the shortcut.".into(),
        };
        (self.status)(text)
    }
}
