//! Why a plan item is blocked, an apply or sync item skipped, or a new address
//! set held: a fixed reason the UI can translate, shown in Russian as is.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    NeedsConfirmation,
    ReadOnly,
    NotResolved,
    NoAddresses,
    NoDomains,
    ExitMissing,
    UnlinkedName,
    NetworkMissing(String),
    TooManyAddresses {
        count: usize,
        max: usize,
    },
    WaitsForDestinations,
    /// Sync: a draft touches the destination.
    Draft,
    /// Sync: the rule is not what UniFork wrote last.
    ChangedOnRouter,
    /// Sync: only an apply through the queue can write the rule.
    NeedsQueue,
    /// Refresh: the new set is empty.
    EmptySet,
    /// Refresh: the set grew or shrank past the thresholds.
    SharpChange {
        before: usize,
        after: usize,
    },
    /// Refresh: the set does not fit into one router rule.
    OverRouterLimit,
}

/// Several reasons, in the order found, as one text.
pub fn joined(reasons: &[Reason]) -> String {
    let texts: Vec<String> = reasons.iter().map(Reason::to_string).collect();
    texts.join("; ")
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Reason::NeedsConfirmation => "нужно подтверждение удаления",
            Reason::ReadOnly => "правило этого типа UniFork пока не правит",
            Reason::NotResolved => {
                "адреса не получены — причина во вкладке «Настройки» этого «Куда»"
            }
            Reason::NoAddresses => "нет адресов",
            Reason::NoDomains => "нет доменов",
            Reason::ExitMissing => "выход недоступен",
            Reason::UnlinkedName => {
                "в роутере уже есть правило с этим именем, не связанное с UniFork"
            }
            Reason::NetworkMissing(network) => return write!(f, "сеть недоступна: {network}"),
            Reason::TooManyAddresses { count, max } => {
                return write!(f, "слишком много адресов: {count} > {max}");
            }
            Reason::WaitsForDestinations => "ждёт «Куда»",
            Reason::Draft => "есть черновик — обновится при применении",
            Reason::ChangedOnRouter => "правило изменено в роутере мимо UniFork",
            Reason::NeedsQueue => "нужно применение через очередь",
            Reason::EmptySet => "пустой набор адресов",
            Reason::SharpChange { before, after } => {
                return write!(f, "резкое изменение: было {before}, стало {after}");
            }
            Reason::OverRouterLimit => "больше лимита роутера",
        };
        f.write_str(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_keeps_order_and_parameters() {
        let reasons = [
            Reason::ExitMissing,
            Reason::NetworkMissing("lab".into()),
            Reason::TooManyAddresses { count: 3, max: 2 },
        ];
        assert_eq!(
            joined(&reasons),
            "выход недоступен; сеть недоступна: lab; слишком много адресов: 3 > 2"
        );
    }
}
