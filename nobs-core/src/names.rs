use serde::Deserialize;

use crate::prometheus::Sample;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Names {
    pub device: String,
    pub interface: String,
    pub interface_state: String,
    pub interface_admin: String,
    pub interface_up: f64,
    pub traffic_in: String,
    pub traffic_out: String,
    pub alerts: String,
    pub bgp: Bgp,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bgp {
    pub metric: String,
    pub good: f64,
    pub peer: String,
    pub family: String,
    pub instance: String,
    pub admin: String,
    pub received_routes: String,
    pub sent_routes: String,
    pub active_routes: String,
    pub suppressed_routes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bgp,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Bgp => "BGP sessions",
        }
    }
}

impl Default for Names {
    fn default() -> Self {
        Names {
            device: "device".to_string(),
            interface: "name".to_string(),
            interface_state: "interface_oper_state".to_string(),
            interface_admin: "interface_admin_state".to_string(),
            interface_up: 1.0,
            traffic_in: "interface_in_octets".to_string(),
            traffic_out: "interface_out_octets".to_string(),
            alerts: "ALERTS".to_string(),
            bgp: Bgp::default(),
        }
    }
}

impl Default for Bgp {
    fn default() -> Self {
        Bgp {
            metric: "bgp_oper_state".to_string(),
            good: 1.0,
            peer: "peer_address".to_string(),
            family: "afi_safi_name".to_string(),
            instance: "name".to_string(),
            admin: "bgp_admin_state".to_string(),
            received_routes: "bgp_received_routes".to_string(),
            sent_routes: "bgp_sent_routes".to_string(),
            active_routes: "bgp_active_routes".to_string(),
            suppressed_routes: "bgp_suppressed_routes".to_string(),
        }
    }
}

impl Names {
    pub fn kinds(&self) -> &'static [Kind] {
        &[Kind::Bgp]
    }

    pub fn metric(&self, kind: Kind) -> &str {
        match kind {
            Kind::Bgp => &self.bgp.metric,
        }
    }

    pub fn good(&self, kind: Kind) -> f64 {
        match kind {
            Kind::Bgp => self.bgp.good,
        }
    }

    pub fn selector(&self) -> String {
        let metrics: Vec<&str> = self
            .kinds()
            .iter()
            .map(|kind| self.metric(*kind))
            .chain([self.interface_admin.as_str(), self.interface_state.as_str()])
            .collect();
        format!(r#"{{__name__=~"{}"}}"#, metrics.join("|"))
    }
}

pub fn found(names: &Names, samples: &[Sample], devices: Option<&[&str]>) -> Vec<Kind> {
    names
        .kinds()
        .iter()
        .copied()
        .filter(|kind| {
            samples.iter().any(|sample| {
                sample.labels.get("__name__").map(String::as_str) == Some(names.metric(*kind))
                    && sample.labels.get(&names.device).is_some_and(|device| {
                        devices.is_none_or(|wanted| wanted.contains(&device.as_str()))
                    })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(metric: &str, device: &str) -> Sample {
        Sample {
            labels: [("__name__", metric), ("device", device)]
                .into_iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            value: 1.0,
        }
    }

    #[test]
    fn the_defaults_are_the_workshop_names() {
        let names = Names::default();

        assert_eq!(names.device, "device");
        assert_eq!(names.interface, "name");
        assert_eq!(names.interface_up, 1.0);
        assert_eq!(names.alerts, "ALERTS");
        assert_eq!(names.metric(Kind::Bgp), "bgp_oper_state");
        assert_eq!(names.good(Kind::Bgp), 1.0);
        assert_eq!(names.bgp.peer, "peer_address");
        assert_eq!(names.bgp.family, "afi_safi_name");
        assert_eq!(names.bgp.instance, "name");
        assert_eq!(names.kinds(), [Kind::Bgp]);
        assert_eq!(Kind::Bgp.title(), "BGP sessions");
    }

    #[test]
    fn the_selector_names_every_kind_and_the_interface_metrics() {
        assert_eq!(
            Names::default().selector(),
            r#"{__name__=~"bgp_oper_state|interface_admin_state|interface_oper_state"}"#
        );
        let mut names = Names::default();
        names.bgp.metric = "bgp_state".to_string();
        names.interface_state = "if_oper".to_string();
        assert_eq!(
            names.selector(),
            r#"{__name__=~"bgp_state|interface_admin_state|if_oper"}"#
        );
    }

    #[test]
    fn a_kind_is_found_when_its_metric_has_a_wanted_device() {
        let names = Names::default();
        let with_bgp = [
            sample("interface_oper_state", "srl1"),
            sample("bgp_oper_state", "srl2"),
        ];
        let without_bgp = [sample("interface_oper_state", "srl1")];

        assert_eq!(found(&names, &with_bgp, None), [Kind::Bgp]);
        assert_eq!(found(&names, &with_bgp, Some(&["srl2"])), [Kind::Bgp]);
        assert!(found(&names, &with_bgp, Some(&["srl1"])).is_empty());
        assert!(found(&names, &without_bgp, None).is_empty());
        assert!(found(&names, &[], None).is_empty());
    }

    #[test]
    fn found_reads_the_metric_and_the_device_label_from_the_map() {
        let mut names = Names::default();
        names.bgp.metric = "bgp_state".to_string();
        names.device = "host".to_string();
        let mut renamed = sample("bgp_state", "srl1");
        let device = renamed.labels.remove("device").unwrap();
        renamed.labels.insert("host".to_string(), device);

        assert_eq!(found(&names, &[renamed], Some(&["srl1"])), [Kind::Bgp]);
        assert!(found(&names, &[sample("bgp_oper_state", "srl1")], None).is_empty());
    }
}
