//! Transport-independent types shared by the Rust gateway and control plane.
//!
//! Tenant identity is resolved from an authenticated gateway credential. It must
//! never be trusted from an agent's request body.

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TenantId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EnvironmentId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaymentProposal {
    pub idempotency_key: String,
    pub tenant_id: TenantId,
    pub environment_id: EnvironmentId,
    pub agent_id: String,
    pub task_id: Option<String>,
    pub customer_id: Option<String>,
    pub resource_origin: String,
    pub scheme: String,
    pub network: String,
    pub asset: String,
    pub pay_to: String,
    /// Raw token units as an integer. Never use floating point for money.
    pub amount_atomic: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApprovalReason {
    FirstPaymentToVendor,
    PriceSpike,
    PolicyRequiresHumanReview,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DenialReason {
    UnsupportedScheme,
    UnsupportedNetwork,
    AssetNotAllowed,
    RecipientNotAllowed,
    PerPaymentLimitExceeded,
    HourlyBudgetExceeded,
    DailyBudgetExceeded,
    RepeatCircuitBreaker,
    StalePolicy,
    ReservationUnavailable,
    PolicyUnavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolicyDecision {
    Allow,
    AskForApproval(ApprovalReason),
    Deny(DenialReason),
}

mod payment_flow;
mod policy;

pub use payment_flow::{
    ApprovalGate, BudgetReservations, PaymentFlowError, PreparedPayment, ReservationId, Signer,
    authorize_and_sign,
};
pub use policy::{ObservedSpend, PaymentPolicy, evaluate_payment};
