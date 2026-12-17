//! The tunnel has its own high-metric default route. It can win while the
//! physical adapter is rebinding, but it is never an upstream network.
type Route = (u32, u32); // interface index and IPv4 source

#[derive(Default)]
pub(crate) struct Network {
    last: Option<Route>,
    missing: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change {
    None,
    Lost,
    Returned,
    Interface,
    Source,
}

impl Network {
    pub(crate) fn observe(&mut self, best: Option<Route>, tunnel: Option<u32>) -> Change {
        let Some(current) = best.filter(|&(index, source)| Some(index) != tunnel && source != 0)
        else {
            return if std::mem::replace(&mut self.missing, true) {
                Change::None
            } else {
                Change::Lost
            };
        };
        let returned = std::mem::take(&mut self.missing);
        match self.last.replace(current) {
            Some(old) if old.0 != current.0 => Change::Interface,
            Some(old) if old.1 != current.1 => Change::Source,
            _ if returned => Change::Returned,
            _ => Change::None,
        }
    }
}

impl Change {
    pub(crate) fn reconnect(&self, stale: bool) -> bool {
        matches!(self, Self::Interface | Self::Source) || (*self == Self::Returned && stale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const LAN: Option<Route> = Some((1, 10));

    #[test]
    fn keep_healthy_adapter_through_route_loss() {
        let mut network = Network::default();
        assert_eq!(network.observe(LAN, None), Change::None);
        for loss in [None, Some((9, 99)), Some((1, 0))] {
            assert_eq!(network.observe(loss, Some(9)), Change::Lost);
            assert_eq!(network.observe(None, Some(9)), Change::None);
            let event = network.observe(LAN, Some(9));
            assert_eq!(event, Change::Returned);
            assert!(!event.reconnect(false));
            assert!(event.reconnect(true));
        }
    }

    #[test]
    fn first_route_after_startup_is_not_a_change() {
        let mut network = Network::default();
        network.observe(None, None);
        let event = network.observe(LAN, Some(9));
        assert!(!event.reconnect(false));
        assert!(event.reconnect(true));
    }

    #[test]
    fn changes_reconnect_even_with_a_fresh_handshake() {
        for gap in [false, true] {
            for (route, expected) in [((2, 10), Change::Interface), ((1, 11), Change::Source)] {
                let mut network = Network::default();
                network.observe(LAN, None);
                if gap {
                    network.observe(None, Some(9));
                }
                let event = network.observe(Some(route), Some(9));
                assert_eq!(event, expected);
                assert!(event.reconnect(false));
                assert_eq!(network.observe(Some(route), Some(9)), Change::None);
            }
        }
    }
}
