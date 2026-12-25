//! Budgets that hold while many calls run at once.
//!
//! Checking "is there money left?" before a call is not enough: a hundred calls can pass the check
//! together. So each call first sets aside the most it can cost, and pays the real price afterwards.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Billionths of a US dollar. Whole numbers, so that sums are exact.
pub type NanoUsd = u64;

pub const USD: NanoUsd = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Balance {
    pub limit: NanoUsd,
    pub spent: NanoUsd,
    /// Set aside for calls that are running.
    pub reserved: NanoUsd,
}

#[derive(Clone, Debug)]
pub struct Budget(Arc<Mutex<Balance>>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the budget has {left} billionths of a dollar left, and this call could cost {needed}")]
pub struct OverBudget {
    pub needed: NanoUsd,
    pub left: NanoUsd,
}

impl Budget {
    pub fn new(limit: NanoUsd) -> Self {
        Self(Arc::new(Mutex::new(Balance {
            limit,
            spent: 0,
            reserved: 0,
        })))
    }

    pub fn balance(&self) -> Balance {
        *self.lock()
    }

    pub fn reserve(&self, amount: NanoUsd) -> Result<Reservation, OverBudget> {
        let mut balance = self.lock();
        let left = balance
            .limit
            .saturating_sub(balance.spent.saturating_add(balance.reserved));
        if amount > left {
            return Err(OverBudget {
                needed: amount,
                left,
            });
        }
        balance.reserved += amount;
        Ok(Reservation {
            budget: self.clone(),
            amount,
            open: true,
        })
    }

    /// The numbers stay correct if a thread panicked, because every change is a single step.
    fn lock(&self) -> MutexGuard<'_, Balance> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Money set aside for one call.
///
/// If it is dropped without [`pay`](Self::pay) or [`release`](Self::release), the whole amount counts
/// as spent. That happens when a client hangs up or a call times out: the API may still have done the
/// work, and the bill would come without a reply that says how high it is.
#[must_use = "dropping a reservation spends all of it"]
#[derive(Debug)]
pub struct Reservation {
    budget: Budget,
    amount: NanoUsd,
    open: bool,
}

impl Reservation {
    /// The call cost this much. It is counted in full, even if it is more than was set aside.
    pub fn pay(mut self, cost: NanoUsd) {
        self.close(cost);
    }

    /// The call surely cost nothing.
    pub fn release(mut self) {
        self.close(0);
    }

    fn close(&mut self, cost: NanoUsd) {
        if std::mem::replace(&mut self.open, false) {
            let mut balance = self.budget.lock();
            balance.reserved -= self.amount;
            balance.spent = balance.spent.saturating_add(cost);
        }
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.close(self.amount);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_set_aside_cannot_be_used_twice() {
        let budget = Budget::new(100);
        let first = budget.reserve(60).unwrap();
        assert_eq!(
            budget.reserve(60).unwrap_err(),
            OverBudget {
                needed: 60,
                left: 40
            }
        );
        first.pay(10);
        assert_eq!(
            budget.balance(),
            Balance {
                limit: 100,
                spent: 10,
                reserved: 0
            }
        );
        budget.reserve(60).unwrap().release();
        assert_eq!(budget.balance().spent, 10);
    }

    #[test]
    fn an_unknown_outcome_counts_in_full() {
        let budget = Budget::new(100);
        drop(budget.reserve(60).unwrap());
        assert_eq!(
            budget.balance(),
            Balance {
                limit: 100,
                spent: 60,
                reserved: 0
            }
        );
    }

    #[test]
    fn threads_together_never_pass_the_limit() {
        let budget = Budget::new(1_000);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..1_000 {
                        if let Ok(reservation) = budget.reserve(7) {
                            let Balance {
                                limit,
                                spent,
                                reserved,
                            } = budget.balance();
                            assert!(spent + reserved <= limit);
                            reservation.pay(5);
                        }
                    }
                });
            }
        });
        let Balance {
            limit,
            spent,
            reserved,
        } = budget.balance();
        assert_eq!(reserved, 0);
        assert!(spent <= limit && spent > limit - 7, "spent {spent}");
    }
}
