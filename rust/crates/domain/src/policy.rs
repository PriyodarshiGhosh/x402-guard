use crate::{
    ApprovalReason, DenialReason, EnvironmentId, PaymentProposal, PolicyDecision, TenantId,
};

/// A versioned, tenant/environment-scoped policy snapshot supplied by the
/// control plane. Amounts use the token's smallest units, never floating point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaymentPolicy {
    pub tenant_id: TenantId,
    pub environment_id: EnvironmentId,
    pub version: u64,
    pub allowed_schemes: Vec<String>,
    pub allowed_networks: Vec<String>,
    pub allowed_assets: Vec<String>,
    pub allowed_recipients: Vec<String>,
    pub max_per_payment_atomic: u128,
    pub max_hourly_atomic: u128,
    pub max_daily_atomic: u128,
    /// Maximum number of attempts already observed in the configured window.
    pub max_endpoint_attempts: u32,
    pub require_approval_for_first_recipient: bool,
    pub require_approval_for_price_spike: bool,
}

/// Spend and circuit-breaker counters read for the same tenant/environment.
/// The production control plane must supply these from an atomic reservation
/// transaction; a read followed by a separate write would allow concurrent
/// agents to exceed their shared budget.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObservedSpend {
    pub hourly_atomic: u128,
    pub daily_atomic: u128,
    pub endpoint_attempts_in_window: u32,
    pub first_payment_to_recipient: bool,
    pub price_spike: bool,
}

/// Evaluate an x402 proposal against one authenticated tenant's policy.
/// Unknown schemes, networks, assets, and recipients are denied by default.
/// A caller must persist/reserve an allowed proposal before invoking a signer.
pub fn evaluate_payment(
    proposal: &PaymentProposal,
    policy: &PaymentPolicy,
    observed: &ObservedSpend,
) -> PolicyDecision {
    if proposal.tenant_id != policy.tenant_id || proposal.environment_id != policy.environment_id {
        return PolicyDecision::Deny(DenialReason::PolicyUnavailable);
    }

    if !policy.allowed_schemes.iter().any(|v| v == &proposal.scheme) {
        return PolicyDecision::Deny(DenialReason::UnsupportedScheme);
    }
    if !policy
        .allowed_networks
        .iter()
        .any(|v| v == &proposal.network)
    {
        return PolicyDecision::Deny(DenialReason::UnsupportedNetwork);
    }
    if !policy
        .allowed_assets
        .iter()
        .any(|v| v.eq_ignore_ascii_case(&proposal.asset))
    {
        return PolicyDecision::Deny(DenialReason::AssetNotAllowed);
    }
    if !policy
        .allowed_recipients
        .iter()
        .any(|v| v.eq_ignore_ascii_case(&proposal.pay_to))
    {
        return PolicyDecision::Deny(DenialReason::RecipientNotAllowed);
    }
    if proposal.amount_atomic > policy.max_per_payment_atomic {
        return PolicyDecision::Deny(DenialReason::PerPaymentLimitExceeded);
    }

    // checked_add fails closed on integer overflow.
    if observed
        .hourly_atomic
        .checked_add(proposal.amount_atomic)
        .is_none_or(|total| total > policy.max_hourly_atomic)
    {
        return PolicyDecision::Deny(DenialReason::HourlyBudgetExceeded);
    }
    if observed
        .daily_atomic
        .checked_add(proposal.amount_atomic)
        .is_none_or(|total| total > policy.max_daily_atomic)
    {
        return PolicyDecision::Deny(DenialReason::DailyBudgetExceeded);
    }
    if observed.endpoint_attempts_in_window >= policy.max_endpoint_attempts {
        return PolicyDecision::Deny(DenialReason::RepeatCircuitBreaker);
    }
    if policy.require_approval_for_first_recipient && observed.first_payment_to_recipient {
        return PolicyDecision::AskForApproval(ApprovalReason::FirstPaymentToVendor);
    }
    if policy.require_approval_for_price_spike && observed.price_spike {
        return PolicyDecision::AskForApproval(ApprovalReason::PriceSpike);
    }

    PolicyDecision::Allow
}
