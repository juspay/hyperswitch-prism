//! GraphQL query/mutation strings for the Tesouro connector.
//!
//! Kept in a dedicated module (mirroring the Hyperswitch `tesouro_queries` layout) so the
//! transformer logic in `transformers.rs` stays readable and the raw GraphQL documents live
//! in one discoverable place.

/// GraphQL mutation for the SetupMandate flow. `verifyAccount` runs a zero-amount
/// account verification and, on success, returns a stored-credential token used as the
/// mandate id for subsequent MITs.
pub const SETUP_MANDATE: &str = "mutation VerifyAccount(
    $verifyAccountInput: VerifyAccountInput!
) {
    verifyAccount(
        verifyAccountInput: $verifyAccountInput
    ) {
        verifyAccountResponse {
            paymentId
            transactionId
            processorResponseCode
            message
            tokenDetails { token }
            activityDate
            networkTransactionId
            networkResponseDetails { networkResponseCode }
            advice { networkAdviceCode }
        }
        errors {
            ... on InternalServiceError { message transactionId processorResponseCode }
            ... on AcceptorNotFoundError { message transactionId processorResponseCode }
            ... on RuleInViolationError { message transactionId processorResponseCode }
            ... on SyntaxOnNetworkResponseError { message transactionId processorResponseCode }
            ... on TimeoutOnNetworkResponseError { message transactionId processorResponseCode }
            ... on ValidationFailureError { message processorResponseCode transactionId }
            ... on UnknownCardError { message processorResponseCode transactionId }
            ... on TokenNotFoundError { message processorResponseCode transactionId }
            ... on InvalidTokenError { message processorResponseCode transactionId }
            ... on RouteNotFoundError { message processorResponseCode transactionId }
        }
    }
}";

/// GraphQL mutation for the Authorize flow (customer-initiated / CIT). Returns an
/// approval or decline; when storing a mandate it also returns the stored-credential token.
pub const AUTHORIZE_TRANSACTION: &str = "mutation AuthorizeCustomerInitiatedTransaction(
    $authorizeCustomerInitiatedTransactionInput: AuthorizeCustomerInitiatedTransactionInput!
) {
    authorizeCustomerInitiatedTransaction(
        authorizeCustomerInitiatedTransactionInput: $authorizeCustomerInitiatedTransactionInput
    ) {
        authorizationResponse {
            paymentId
            transactionId
            processorResponseCode
            message
            tokenDetails { token }
            activityDate
            networkTransactionId
            networkResponseDetails { networkResponseCode }
            advice { networkAdviceCode }
        }
        errors {
            ... on InternalServiceError { message transactionId processorResponseCode }
            ... on AcceptorNotFoundError { message transactionId processorResponseCode }
            ... on RuleInViolationError { message transactionId processorResponseCode }
            ... on SyntaxOnNetworkResponseError { message transactionId processorResponseCode }
            ... on TimeoutOnNetworkResponseError { message transactionId processorResponseCode }
            ... on ValidationFailureError { message processorResponseCode transactionId }
            ... on UnknownCardError { message processorResponseCode transactionId }
            ... on TokenNotFoundError { message processorResponseCode transactionId }
            ... on InvalidTokenError { message processorResponseCode transactionId }
            ... on RouteNotFoundError { message processorResponseCode transactionId }
        }
    }
}";

/// GraphQL mutation for the RepeatPayment flow (merchant-initiated / MIT). Charges a
/// stored-credential acquirer token obtained during the SetupMandate/Authorize leg.
pub const AUTHORIZE_RECURRING: &str = "mutation AuthorizeRecurring(
    $authorizeRecurringInput: AuthorizeRecurringInput!
) {
    authorizeRecurring(
        authorizeRecurringInput: $authorizeRecurringInput
    ) {
        authorizationResponse {
            paymentId
            transactionId
            processorResponseCode
            message
            tokenDetails { token }
            activityDate
            networkTransactionId
            networkResponseDetails { networkResponseCode }
            advice { networkAdviceCode }
        }
        errors {
            ... on InternalServiceError { message transactionId processorResponseCode }
            ... on AcceptorNotFoundError { message transactionId processorResponseCode }
            ... on RuleInViolationError { message transactionId processorResponseCode }
            ... on SyntaxOnNetworkResponseError { message transactionId processorResponseCode }
            ... on TimeoutOnNetworkResponseError { message transactionId processorResponseCode }
            ... on ValidationFailureError { message processorResponseCode transactionId }
            ... on UnknownCardError { message processorResponseCode transactionId }
            ... on TokenNotFoundError { message processorResponseCode transactionId }
            ... on InvalidTokenError { message processorResponseCode transactionId }
            ... on RouteNotFoundError { message processorResponseCode transactionId }
            ... on PriorPaymentNotFoundError { message processorResponseCode transactionId }
        }
    }
}";

/// Payment and refund reconciliation using the operation transaction ID.
pub const SYNC_TRANSACTION: &str = "query PaymentTransaction($paymentTransactionId: UUID!) {
    paymentTransaction(id: $paymentTransactionId) {
        __typename
        id
        paymentId
        transactionType
        processorResponseCode
        processorResponseMessage
    }
}";

pub const CAPTURE_TRANSACTION: &str =
    "mutation CaptureAuthorization($captureAuthorizationInput: CaptureAuthorizationInput!) {
    captureAuthorization(captureAuthorizationInput: $captureAuthorizationInput) {
        captureAuthorizationResponse {
            transactionId
            paymentId
            processorResponseCode
            message
            networkResponseDetails { networkResponseCode }
        }
        errors {
            ... on InternalServiceError { message transactionId processorResponseCode }
            ... on RuleInViolationError { message transactionId processorResponseCode }
            ... on SyntaxOnNetworkResponseError { message transactionId processorResponseCode }
            ... on TimeoutOnNetworkResponseError { message transactionId processorResponseCode }
            ... on ValidationFailureError { message transactionId processorResponseCode }
            ... on PriorPaymentNotFoundError { message transactionId processorResponseCode }
            ... on RouteNotFoundError { message transactionId processorResponseCode }
        }
    }
}";

pub const VOID_TRANSACTION: &str =
    "mutation ReverseTransaction($reverseTransactionInput: ReverseTransactionInput!) {
    reverseTransaction(reverseTransactionInput: $reverseTransactionInput) {
        reverseTransactionResponse {
            transactionId
            paymentId
            processorResponseCode
            message
            networkResponseDetails { networkResponseCode }
        }
        errors {
            ... on InternalServiceError { message transactionId processorResponseCode }
            ... on RuleInViolationError { message transactionId processorResponseCode }
            ... on SyntaxOnNetworkResponseError { message transactionId processorResponseCode }
            ... on TimeoutOnNetworkResponseError { message transactionId processorResponseCode }
            ... on ValidationFailureError { message transactionId processorResponseCode }
            ... on PriorTransactionNotFoundError { message transactionId processorResponseCode }
            ... on RouteNotFoundError { message transactionId processorResponseCode }
        }
    }
}";

pub const REFUND_TRANSACTION: &str =
    "mutation RefundPreviousPayment($refundPreviousPaymentInput: RefundPreviousPaymentInput!) {
    refundPreviousPayment(refundPreviousPaymentInput: $refundPreviousPaymentInput) {
        refundPreviousPaymentResponse {
            transactionId
            paymentId
            processorResponseCode
            message
            networkResponseDetails { networkResponseCode }
        }
        errors {
            ... on InternalServiceError { message transactionId processorResponseCode }
            ... on RuleInViolationError { message transactionId processorResponseCode }
            ... on SyntaxOnNetworkResponseError { message transactionId processorResponseCode }
            ... on TimeoutOnNetworkResponseError { message transactionId processorResponseCode }
            ... on ValidationFailureError { message transactionId processorResponseCode }
            ... on PriorPaymentNotFoundError { message transactionId processorResponseCode }
            ... on RouteNotFoundError { message transactionId processorResponseCode }
        }
    }
}";

pub const INCREMENT_AUTHORIZATION: &str =
    "mutation IncrementAuthorization($incrementAuthorizationInput: IncrementAuthorizationInput!) {
    incrementAuthorization(incrementAuthorizationInput: $incrementAuthorizationInput) {
        incrementAuthorizationResponse {
            transactionId
            paymentId
            processorResponseCode
            message
            networkResponseDetails { networkResponseCode }
        }
        errors {
            ... on InternalServiceError { message transactionId processorResponseCode }
            ... on RuleInViolationError { message transactionId processorResponseCode }
            ... on SyntaxOnNetworkResponseError { message transactionId processorResponseCode }
            ... on TimeoutOnNetworkResponseError { message transactionId processorResponseCode }
            ... on ValidationFailureError { message transactionId processorResponseCode }
            ... on PriorPaymentNotFoundError { message transactionId processorResponseCode }
            ... on RouteNotFoundError { message transactionId processorResponseCode }
        }
    }
}";
