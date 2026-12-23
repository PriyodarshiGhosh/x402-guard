use crate::{ObservedSpend, PaymentPolicy, PaymentProposal, PolicyDecision, evaluate_payment};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReservationId(pub String);

/// Customer-controlled signing boundary. Concrete x402 adapters implement this
/// with the selected scheme signer; the control plane never implements it.
pub trait Signer {
    type SignedPayment;
    type Error;

    fn sign(&mut self, proposal: &PaymentProposal) -> Result<Self::SignedPayment, Self::Error>;
}

/// The durable implementation must atomically verify tenant/environment,
/// idempotency key, policy version, and shared spend limits in one transaction.
/// It must return an error when persistence or the database is unavailable.
pub trait BudgetReservations {
    type Error;

    fn reserve(
        &mut self,
        proposal: &PaymentProposal,
        policy_version: u64,
    ) -> Result<ReservationId, Self::Error>;
}

pub trait ApprovalGate {
    type Error;

    fn approve(
        &mut self,
        proposal: &PaymentProposal,
        decision: &PolicyDecision,
    ) -> Result<bool, Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum PaymentFlowError<ReservationError, ApprovalError, SigningError> {
    Denied(PolicyDecision),
    ApprovalDeclined,
    ApprovalUnavailable(ApprovalError),
    ReservationUnavailable(ReservationError),
    SigningFailed(SigningError),
}

#[derive(Debug)]
pub struct PreparedPayment<SignedPayment> {
    pub reservation_id: ReservationId,
    pub signed_payment: SignedPayment,
}

/// Runs the pre-sign safety boundary. `observed` is a fast local evaluation
/// hint; the reservation store remains authoritative and must re-check limits
/// atomically to handle other agents paying concurrently.
pub fn authorize_and_sign<R, A, S>(
    proposal: &PaymentProposal,
    policy: &PaymentPolicy,
    observed: &ObservedSpend,
    reservations: &mut R,
    approvals: &mut A,
    signer: &mut S,
) -> Result<PreparedPayment<S::SignedPayment>, PaymentFlowError<R::Error, A::Error, S::Error>>
where
    R: BudgetReservations,
    A: ApprovalGate,
    S: Signer,
{
    let decision = evaluate_payment(proposal, policy, observed);
    match &decision {
        PolicyDecision::Deny(_) => return Err(PaymentFlowError::Denied(decision)),
        PolicyDecision::AskForApproval(_) => {
            let approved = approvals
                .approve(proposal, &decision)
                .map_err(PaymentFlowError::ApprovalUnavailable)?;
            if !approved {
                return Err(PaymentFlowError::ApprovalDeclined);
            }
        }
        PolicyDecision::Allow => {}
    }

    // This is deliberately before signing. The durable implementation performs
    // the authoritative budget check and reservation atomically.
    let reservation_id = reservations
        .reserve(proposal, policy.version)
        .map_err(PaymentFlowError::ReservationUnavailable)?;
    let signed_payment = signer
        .sign(proposal)
        .map_err(PaymentFlowError::SigningFailed)?;

    Ok(PreparedPayment {
        reservation_id,
        signed_payment,
    })
}
