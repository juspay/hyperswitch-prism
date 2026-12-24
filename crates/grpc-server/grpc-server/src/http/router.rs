use axum::{
    routing::{get, post},
    Router,
};

use super::{handlers, state::AppState};
use crate::dependency_health::DependencyHealth;

pub(crate) fn dependency_health_router(health: DependencyHealth) -> Router {
    Router::new()
        .route(
            "/health/dependencies",
            get(handlers::health::check_dependencies),
        )
        .with_state(health)
}

pub fn create_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(handlers::health::health))
        .route(
            "/composite/payments/authorize",
            post(handlers::composite::payments::authorize),
        )
        .route(
            "/composite/payments/get",
            post(handlers::composite::payments::get),
        )
        .route(
            "/composite/payments/register",
            post(handlers::composite::payments::setup_recurring),
        )
        .route(
            "/composite/refunds/refund",
            post(handlers::composite::payments::refund),
        )
        .route(
            "/composite/refunds/get",
            post(handlers::composite::refunds::refund_get),
        )
        .route(
            "/composite/payments/void",
            post(handlers::composite::payments::void),
        )
        .route(
            "/composite/payments/capture",
            post(handlers::composite::payments::capture),
        )
        .route(
            "/composite/payments/verify_redirect_response",
            post(handlers::composite::payments::verify_redirect_response),
        )
        .route(
            "/composite/events/handle",
            post(handlers::composite::events::handle_event),
        )
        .route(
            "/composite/events/notify",
            post(handlers::composite::events::notify),
        )
        // Composite Payment Method Service routes
        .route(
            "/composite/payment_methods/create",
            post(handlers::composite::payment_methods::create),
        )
        .route(
            "/composite/payment_methods/get",
            post(handlers::composite::payment_methods::get),
        )
        .route(
            "/composite/payment_methods/recharge",
            post(handlers::composite::payment_methods::recharge),
        )
        .route(
            "/composite/payment_methods/eligibility",
            post(handlers::composite::payment_methods::eligibility),
        )
        .route(
            "/composite/pre_authenticate",
            post(handlers::composite::payments::pre_authenticate),
        )
        .route(
            "/composite/frm/pre_risk_check",
            post(handlers::composite::frm::pre_risk_check),
        )
        .route(
            "/composite/frm/post_risk_check",
            post(handlers::composite::frm::post_risk_check),
        )
        .route("/payments/authorize", post(handlers::payments::authorize))
        // .route(
        //     "/payments/authorize_only",
        //     post(handlers::payments::authorize_only),
        // )
        .route("/payments/capture", post(handlers::payments::capture))
        .route("/payments/void", post(handlers::payments::void))
        .route(
            "/payments/void_post_capture",
            post(handlers::payments::void_post_capture),
        )
        .route("/payments/get", post(handlers::payments::get_payment))
        .route(
            "/payments/create_order",
            post(handlers::payments::create_order),
        )
        .route(
            "/payments/server_session_authentication_token",
            post(handlers::payments::server_session_authentication_token),
        )
        .route(
            "/payments/create_connector_customer",
            post(handlers::payments::create_connector_customer),
        )
        .route(
            "/payments/create_payment_method_token",
            post(handlers::payments::create_payment_method_token),
        )
        .route(
            "/payments/register",
            post(handlers::payments::setup_recurring),
        )
        // .route(
        //     "/payments/register_only",
        //     post(handlers::payments::register_only),
        // )
        .route(
            "/payments/repeat_everything",
            post(handlers::payments::repeat_everything),
        )
        .route(
            "/payments/revoke_mandate",
            post(handlers::payments::revoke_mandate),
        )
        .route(
            "/payments/get_mandate",
            post(handlers::payments::get_mandate),
        )
        .route("/payments/refund", post(handlers::payments::refund))
        // .route("/payments/dispute", post(handlers::payments::dispute))
        .route(
            "/payments/pre_authenticate",
            post(handlers::payments::pre_authenticate),
        )
        .route(
            "/payments/authenticate",
            post(handlers::payments::authenticate),
        )
        .route(
            "/payments/post_authenticate",
            post(handlers::payments::post_authenticate),
        )
        .route(
            "/payments/server_authentication_token",
            post(handlers::payments::server_authentication_token),
        )
        .route(
            "/payments/client_authentication_token",
            post(handlers::payments::client_authentication_token),
        )
        .route("/payments/transform", post(handlers::payments::transform))
        .route(
            "/payments/verify_redirect_response",
            post(handlers::payments::verify_redirect_response),
        )
        .route(
            "/payment_method/eligibility",
            post(handlers::payments::eligibility),
        )
        // EventService routes
        .route("/events/parse", post(handlers::payments::parse_event))
        .route("/events/handle", post(handlers::payments::handle_event))
        // RefundService routes
        .route("/refunds/get", post(handlers::refunds::get_refund))
        .route(
            "/refunds/void_post_refund",
            post(handlers::refunds::void_post_refund),
        )
        .route(
            "/refunds/transform",
            post(handlers::refunds::transform_refund),
        )
        // DisputeService routes
        .route(
            "/disputes/submit_evidence",
            post(handlers::disputes::submit_evidence),
        )
        .route("/disputes/get", post(handlers::disputes::get_dispute))
        .route("/disputes/defend", post(handlers::disputes::defend_dispute))
        .route("/disputes/accept", post(handlers::disputes::accept_dispute))
        .route(
            "/disputes/transform",
            post(handlers::disputes::transform_dispute),
        )
        .with_state(state)
}
