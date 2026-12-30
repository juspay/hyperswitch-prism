//! Typed connector-status mapping declarations.

/// Counts only parsed outcome declarations, never arbitrary Rust expressions.
#[doc(hidden)]
#[macro_export]
macro_rules! __flow_mapping_outcome_count {
    (@is success; success) => { 1usize };
    (@is failure; failure) => { 1usize };
    (@is non_terminal; non_terminal) => { 1usize };
    (@is no_attempt_status_update; no_attempt_status_update) => { 1usize };
    (@is $expected:ident; $actual:ident) => { 0usize };
    ($expected:ident; $($outcome:ident($($target:ident)?)),* $(,)?) => {
        0usize $(+ $crate::__flow_mapping_outcome_count!(@is $expected; $outcome))*
    };
}

/// Builds the same typed outcome that is used for declaration validation.
#[doc(hidden)]
#[macro_export]
macro_rules! __flow_mapping_outcome {
    ($flow:ident, success, $target:ident) => {
        $crate::paste::paste! {
            Ok($crate::flow_status::ConnectorFlowStatus::Success(
                $crate::flow_status::__status_mapping::[<$flow SuccessStatus>]::$target,
            ))
        }
    };
    ($flow:ident, failure, $target:ident) => {
        $crate::paste::paste! {
            Ok($crate::flow_status::ConnectorFlowStatus::Failure(
                $crate::flow_status::__status_mapping::[<$flow FailureStatus>]::$target,
            ))
        }
    };
    ($flow:ident, non_terminal, $target:ident) => {
        $crate::paste::paste! {
            Ok($crate::flow_status::ConnectorFlowStatus::NonTerminal(
                $crate::flow_status::__status_mapping::[<$flow NonTerminalStatus>]::$target,
            ))
        }
    };
    ($flow:ident, no_attempt_status_update) => {
        Ok($crate::flow_status::ConnectorFlowStatus::NoAttemptStatusUpdate(()))
    };
    ($flow:ident, $($invalid:tt)*) => {
        compile_error!("expected success(Status), failure(Status), non_terminal(Status), or no_attempt_status_update()")
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __validate_flow_mapping_outcomes {
    ($connector_id:expr, CreateOrder, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(@allow_without_success $($mapping)*);
    };
    ($connector_id:expr, PreAuthenticate, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(@allow_without_success $($mapping)*);
    };
    ($connector_id:expr, Authenticate, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(@allow_without_success $($mapping)*);
    };
    ($connector_id:expr, PostAuthenticate, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(@allow_without_success $($mapping)*);
    };
    ($connector_id:expr, Authorize, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(@allow_without_success $($mapping)*);
    };
    ($connector_id:expr, SetupMandate, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(@allow_without_success $($mapping)*);
    };
    ($connector_id:expr, IncrementalAuthorization, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(@require_success_or_no_attempt_status_update $($mapping)*);
    };
    ($connector_id:expr, VoidPC, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(@require_success_or_no_attempt_status_update $($mapping)*);
    };
    ($connector_id:expr, Capture, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(
            @require_success_or_async_ack $connector_id, $($mapping)*
        );
    };
    ($connector_id:expr, Void, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(
            @require_success_or_async_ack $connector_id, $($mapping)*
        );
    };
    ($connector_id:expr, Refund, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(
            @require_success_or_async_ack $connector_id, $($mapping)*
        );
    };
    ($connector_id:expr, $flow:ident, $($mapping:tt)*) => {
        $crate::__validate_flow_mapping_outcomes!(@require_success $($mapping)*);
    };
    (@allow_without_success $($mapping:tt)*) => {
        const _: () = {
            const SUCCESS_COUNT: usize = $crate::__flow_mapping_outcome_count!(success; $($mapping)*);
            const FAILURE_COUNT: usize = $crate::__flow_mapping_outcome_count!(failure; $($mapping)*);
            const NON_TERMINAL_COUNT: usize =
                $crate::__flow_mapping_outcome_count!(non_terminal; $($mapping)*);
            const NO_ATTEMPT_STATUS_UPDATE_COUNT: usize = $crate::__flow_mapping_outcome_count!(no_attempt_status_update; $($mapping)*);

            assert!(
                SUCCESS_COUNT + FAILURE_COUNT + NON_TERMINAL_COUNT > 0,
                "flow status mapping must declare at least one outcome"
            );
            assert!(NO_ATTEMPT_STATUS_UPDATE_COUNT == 0, "no_attempt_status_update is not allowed for this flow");
        };
    };
    (@require_success_or_no_attempt_status_update $($mapping:tt)*) => {
        const _: () = {
            const SUCCESS_COUNT: usize = $crate::__flow_mapping_outcome_count!(success; $($mapping)*);
            const FAILURE_COUNT: usize = $crate::__flow_mapping_outcome_count!(failure; $($mapping)*);
            const NON_TERMINAL_COUNT: usize = $crate::__flow_mapping_outcome_count!(non_terminal; $($mapping)*);
            const NO_ATTEMPT_STATUS_UPDATE_COUNT: usize = $crate::__flow_mapping_outcome_count!(no_attempt_status_update; $($mapping)*);
            assert!(SUCCESS_COUNT + FAILURE_COUNT + NON_TERMINAL_COUNT + NO_ATTEMPT_STATUS_UPDATE_COUNT > 0,
                "flow status mapping must declare at least one outcome");
            assert!(SUCCESS_COUNT > 0 || NO_ATTEMPT_STATUS_UPDATE_COUNT > 0,
                "success or no_attempt_status_update mapping is mandatory for this flow");
        };
    };
    (@require_success $($mapping:tt)*) => {
        const _: () = {
            const SUCCESS_COUNT: usize = $crate::__flow_mapping_outcome_count!(success; $($mapping)*);
            const FAILURE_COUNT: usize = $crate::__flow_mapping_outcome_count!(failure; $($mapping)*);
            const NON_TERMINAL_COUNT: usize =
                $crate::__flow_mapping_outcome_count!(non_terminal; $($mapping)*);
            const NO_ATTEMPT_STATUS_UPDATE_COUNT: usize = $crate::__flow_mapping_outcome_count!(no_attempt_status_update; $($mapping)*);

            assert!(
                SUCCESS_COUNT + FAILURE_COUNT + NON_TERMINAL_COUNT > 0,
                "flow status mapping must declare at least one outcome"
            );
            assert!(
                SUCCESS_COUNT > 0,
                "success mapping is mandatory for this flow"
            );
            assert!(NO_ATTEMPT_STATUS_UPDATE_COUNT == 0, "no_attempt_status_update is not allowed for this flow");
        };
    };
    (@require_success_or_async_ack $connector_id:expr, $($mapping:tt)*) => {
        const _: () = {
            const SUCCESS_COUNT: usize = $crate::__flow_mapping_outcome_count!(success; $($mapping)*);
            const FAILURE_COUNT: usize = $crate::__flow_mapping_outcome_count!(failure; $($mapping)*);
            const NON_TERMINAL_COUNT: usize =
                $crate::__flow_mapping_outcome_count!(non_terminal; $($mapping)*);
            const NO_ATTEMPT_STATUS_UPDATE_COUNT: usize = $crate::__flow_mapping_outcome_count!(no_attempt_status_update; $($mapping)*);

            assert!(
                SUCCESS_COUNT + FAILURE_COUNT + NON_TERMINAL_COUNT > 0,
                "flow status mapping must declare at least one outcome"
            );
            assert!(
                SUCCESS_COUNT > 0
                    || $crate::flow_status::allows_async_ack($connector_id),
                "success mapping is mandatory for terminal flows unless the connector acknowledges asynchronously"
            );
            assert!(NO_ATTEMPT_STATUS_UPDATE_COUNT == 0, "no_attempt_status_update is not allowed for this flow");
        };
    };
}

/// Maps connector-native statuses directly into [`ConnectorFlowStatus`].
///
/// Mapping arms declare `success(Status)`, `failure(Status)`, or
/// `non_terminal(Status)`. Validation counts these declarations, and the same
/// arms generate the executable match. Arbitrary Rust mapping bodies are rejected.
/// Flow-specific rules determine whether a success arm is required; async-ack
/// connectors may omit it for Capture, Void, and Refund. Guards are permitted,
/// so a declared success arm is not a proof that a success outcome is reachable.
/// IncrementalAuthorization and VoidPC may use `no_attempt_status_update()`
/// when their outcome is carried in a flow-specific response status rather than
/// the common AttemptStatus. Other flows cannot use this outcome.
#[macro_export]
macro_rules! impl_flow_status_mapping {
    (
        $(generics: [$($generic:tt)*],)?
        connector: $connector:ty,
        connector_id: $connector_id:expr,
        flow: $flow:ident,
        source: $source:ty,
        context: $context:ty,
        mapping: |$source_value:ident, $context_value:ident| {
            $( $pattern:pat $(if $guard:expr)? => $outcome:ident($($target:ident)?) ),* $(,)?
        },
        runtime: {
            request: $request:ty,
            response: $response:ty,
            source: $source_from:expr,
            context: $context_from:expr $(,)?
        } $(,)?
    ) => {
        $crate::__validate_flow_mapping_outcomes!(
            $connector_id, $flow, $( $outcome($($target)?) ),*
        );

        // Todo: remove DeclaredFlowStatusMapping once every applicable connector flow uses the framework
        impl $(<$($generic)*>)? $crate::flow_status::DeclaredFlowStatusMapping<$flow>
            for $connector
        {}

        $crate::paste::paste! {
            impl $(<$($generic)*>)?
                $crate::flow_status::ConnectorRuntimeStatusMapping<$flow, $request, $response>
                for $connector
            {
                const CONNECTOR_ID: $crate::connector_types::ConnectorVariant = $connector_id;

                fn map_runtime_status<CommonData>(
                    common_data: &CommonData,
                    request: &$request,
                    response: &$response,
                    http_status_code: u16,
                ) -> Result<
                    $crate::flow_status::ConnectorFlowStatus<$flow>,
                    $crate::ConnectorError,
                >
                where
                    CommonData: $crate::flow_status::FlowStatusReader<
                        <$flow as $crate::flow_status::FlowSpec>::Status,
                    >,
                {
                    let source_from: fn(
                        &CommonData,
                        &$request,
                        &$response,
                        u16,
                    ) -> Result<$source, $crate::ConnectorError> = $source_from;
                    let context_from: fn(
                        &CommonData,
                        &$request,
                        &$response,
                        u16,
                    ) -> Result<$context, $crate::ConnectorError> = $context_from;
                    let mapping: fn($source, $context) -> Result<
                        $crate::flow_status::ConnectorFlowStatus<$flow>,
                        $crate::ConnectorError,
                    > = |$source_value, $context_value| {
                        match ($source_value, $context_value) {
                            $( $pattern $(if $guard)? =>
                                $crate::__flow_mapping_outcome!($flow, $outcome $(, $target)?), )*
                        }
                    };

                    let source = source_from(common_data, request, response, http_status_code)?;
                    let context = context_from(common_data, request, response, http_status_code)?;
                    mapping(source, context)
                }
            }
        }
    };

    (
        $(generics: [$($generic:tt)*],)?
        connector: $connector:ty,
        connector_id: $connector_id:expr,
        flow: $flow:ident,
        source: $source:ty,
        mapping: |$source_value:ident| {
            $( $pattern:pat $(if $guard:expr)? => $outcome:ident($($target:ident)?) ),* $(,)?
        },
        runtime: {
            request: $request:ty,
            response: $response:ty,
            source: $source_from:expr $(,)?
        } $(,)?
    ) => {
        $crate::__validate_flow_mapping_outcomes!(
            $connector_id, $flow, $( $outcome($($target)?) ),*
        );

        // Todo: remove DeclaredFlowStatusMapping once every applicable connector flow uses the framework
       impl $(<$($generic)*>)? $crate::flow_status::DeclaredFlowStatusMapping<$flow>
            for $connector
        {}

        $crate::paste::paste! {
            impl $(<$($generic)*>)?
                $crate::flow_status::ConnectorRuntimeStatusMapping<$flow, $request, $response>
                for $connector
            {
                const CONNECTOR_ID: $crate::connector_types::ConnectorVariant = $connector_id;

                fn map_runtime_status<CommonData>(
                    common_data: &CommonData,
                    request: &$request,
                    response: &$response,
                    http_status_code: u16,
                ) -> Result<
                    $crate::flow_status::ConnectorFlowStatus<$flow>,
                    $crate::ConnectorError,
                >
                where
                    CommonData: $crate::flow_status::FlowStatusReader<
                        <$flow as $crate::flow_status::FlowSpec>::Status,
                    >,
                {
                    let source_from: fn(
                        &CommonData,
                        &$request,
                        &$response,
                        u16,
                    ) -> Result<$source, $crate::ConnectorError> = $source_from;
                    let mapping: fn($source) -> Result<
                        $crate::flow_status::ConnectorFlowStatus<$flow>,
                        $crate::ConnectorError,
                    > = |$source_value| {
                        match $source_value {
                            $( $pattern $(if $guard)? =>
                                $crate::__flow_mapping_outcome!($flow, $outcome $(, $target)?), )*
                        }
                    };

                    let source = source_from(common_data, request, response, http_status_code)?;
                    mapping(source)
                }
            }
        }
    };

}
/// Refund connectors use the same typed mapping contract as payment connectors.
#[macro_export]
macro_rules! impl_refund_flow_status_mapping {
    ($($tokens:tt)*) => {
        $crate::impl_flow_status_mapping! { $($tokens)* }
    };
}
