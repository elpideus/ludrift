//! What GNOME tells about its screens: Mutter's `org.gnome.Mutter.DisplayConfig`. There a variable
//! refresh rate is a mode of the screen, beside the fixed one.

use super::More;
use std::collections::HashMap;
use zbus::zvariant::OwnedValue;

const SERVICE: &str = "org.gnome.Mutter.DisplayConfig";

type Properties = HashMap<String, OwnedValue>;
/// Connector, vendor, product, serial.
type Spec = (String, String, String, String);
/// Id, width, height, refresh rate, scales, properties.
type Mode = (String, i32, i32, f64, f64, Vec<f64>, Properties);
type Monitor = (Spec, Vec<Mode>, Properties);
type Logical = (i32, i32, f64, u32, bool, Vec<Spec>, Properties);

pub fn ask() -> Option<Vec<More>> {
    let session = zbus::blocking::Connection::session().ok()?;
    let reply = session
        .call_method(
            Some(SERVICE),
            "/org/gnome/Mutter/DisplayConfig",
            Some(SERVICE),
            "GetCurrentState",
            &(),
        )
        .ok()?;
    let body = reply.body();
    let (_, monitors, places, _): (u32, Vec<Monitor>, Vec<Logical>, Properties) =
        body.deserialize().ok()?;
    let mut all: Vec<More> = monitors.iter().map(read).collect();
    for m in &mut all {
        m.order = order(&m.name, &places);
    }
    Some(all)
}

/// Mutter marks one place on the desktop as the primary; the screens that show it are first.
fn order(connector: &str, places: &[Logical]) -> Option<u32> {
    let place = places
        .iter()
        .find(|(.., screens, _)| screens.iter().any(|s| s.0 == connector))?;
    Some(u32::from(!place.4))
}

fn read((spec, modes, about): &Monitor) -> More {
    let is = |p: &Properties, name: &str| {
        p.get(name)
            .and_then(|v| v.downcast_ref::<bool>().ok())
            .unwrap_or(false)
    };
    let varies = |p: &Properties| {
        p.get("refresh-rate-mode")
            .and_then(|v| v.downcast_ref::<&str>().ok())
            == Some("variable")
    };
    // no such mode can also mean that GNOME hides it: the kernel knows
    let vrr = modes.iter().any(|m| varies(&m.6)).then_some(true);
    // 1: BT.2100, which is HDR. An older GNOME tells none of it.
    let color = |v: &OwnedValue| v.downcast_ref::<u32>().ok();
    let hdr_on = about.get("color-mode").and_then(color).map(|m| m == 1);
    let hdr = about
        .get("supported-color-modes")
        .and_then(|v| Vec::<u32>::try_from(v.try_clone().ok()?).ok())
        .map(|modes| modes.contains(&1));
    More {
        name: spec.0.clone(),
        modes: modes
            .iter()
            .map(|m| (m.1, m.2, (m.3 * 1000.).round() as i32))
            .collect(),
        order: None,
        vrr,
        vrr_on: modes
            .iter()
            .find(|m| is(&m.6, "is-current"))
            .map(|m| varies(&m.6)),
        hdr,
        hdr_on,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value;

    fn properties(of: Vec<(&str, Value<'static>)>) -> Properties {
        of.into_iter()
            .map(|(k, v)| (k.to_string(), v.try_to_owned().unwrap()))
            .collect()
    }

    fn mode(rate: f64, of: Vec<(&str, Value<'static>)>) -> Mode {
        let id = format!("2560x1440@{rate}");
        (id, 2560, 1440, rate, 1., vec![1., 2.], properties(of))
    }

    #[test]
    fn the_primary_place_is_first() {
        let place = |primary: bool, connector: &str| {
            let spec = (connector.into(), "V".into(), "P".into(), "S".into());
            (0, 0, 1., 0, primary, vec![spec], Properties::new())
        };
        let places = [place(false, "DP-1"), place(true, "HDMI-1")];
        assert_eq!(order("HDMI-1", &places), Some(0));
        assert_eq!(order("DP-1", &places), Some(1));
        assert_eq!(order("DP-2", &places), None, "it's off");
    }

    #[test]
    fn a_variable_rate_is_a_mode_of_the_screen() {
        let spec = ("DP-1".into(), "V".into(), "P".into(), "S".into());
        let variable = || ("refresh-rate-mode", Value::from("variable"));
        let current = || ("is-current", Value::from(true));
        let modes = vec![
            mode(143.97, vec![variable()]),
            mode(143.97, vec![]),
            mode(59.95, vec![current()]),
        ];
        let about = properties(vec![
            ("color-mode", Value::from(0u32)),
            ("supported-color-modes", Value::from(vec![0u32, 1])),
        ]);
        let m = read(&(spec, modes, about));
        assert_eq!((m.vrr, m.vrr_on), (Some(true), Some(false)));
        assert_eq!((m.hdr, m.hdr_on), (Some(true), Some(false)));
        assert_eq!(m.modes[0], (2560, 1440, 143970));

        let spec = ("DP-1".into(), "V".into(), "P".into(), "S".into());
        let modes = vec![mode(143.97, vec![current(), variable()])];
        let m = read(&(spec, modes, Properties::new()));
        assert_eq!((m.vrr_on, m.hdr, m.hdr_on), (Some(true), None, None));
    }
}
