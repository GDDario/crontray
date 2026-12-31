//! A trigger is not a success, and no code outside the model can say it is.

use crontray::scheduler::models::{ExecutionResult, SuccessKind, SuccessProof};

fn main() {
    let _ = ExecutionResult::ConfirmedSuccess(SuccessProof(SuccessKind::ExitZero));
}
