use crate::connectors::cybersource::CybersourceRouterData;
use domain_types::{
    connector_flow::Authorize,
    connector_types::{PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData},
    errors::IntegrationError,
    payment_method_data::{self, PaymentMethodDataTypes},
    router_data_v2::RouterDataV2,
};
use hyperswitch_masking::{ExposeInterface, Secret};
use serde::Serialize;

use super::*;

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &CybersourceRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        payment_method_data::BankDebitData,
    )> for CybersourcePaymentsRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        (item, bank_debit_data): (
            &CybersourceRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            payment_method_data::BankDebitData,
        ),
    ) -> Result<Self, Self::Error> {
        match bank_debit_data {
            payment_method_data::BankDebitData::AchBankDebit {
                account_number,
                routing_number,
                bank_type,
                ..
            } => {
                let email = item
                    .router_data
                    .resource_common_data
                    .get_billing_email()
                    .or(item.router_data.request.get_email())?;
                let bill_to = build_bill_to(
                    item.router_data.resource_common_data.get_optional_billing(),
                    email,
                )?;
                let order_information = OrderInformationWithBill::try_from((item, Some(bill_to)))?;

                let account_type = match bank_type {
                    Some(common_enums::BankType::Savings) => ECheckAccountType::Savings,
                    // Default to Checking when bank_type is unspecified — matches
                    // Cybersource's most common ACH usage and mirrors typical merchant input.
                    Some(common_enums::BankType::Checking) | None => ECheckAccountType::Checking,
                    Some(common_enums::BankType::Transmission)
                    | Some(common_enums::BankType::Current)
                    | Some(common_enums::BankType::Bond)
                    | Some(common_enums::BankType::SubscriptionShare)
                    | Some(common_enums::BankType::Salary)
                    | Some(common_enums::BankType::Payment) => {
                        return Err(error_stack::report!(IntegrationError::NotSupported {
                            message:
                                domain_types::utils::get_unimplemented_payment_method_error_message(
                                    "Cybersource",
                                ),
                            connector: "Cybersource",
                            context: Default::default(),
                        }));
                    }
                };

                let payment_information =
                    PaymentInformation::ECheck(Box::new(ECheckPaymentInformation {
                        bank: ECheckBank {
                            account: ECheckBankAccount {
                                number: account_number,
                                account_type,
                            },
                            routing_number,
                        },
                        payment_type: ECheckPaymentType {
                            name: Secret::new("check".to_string()),
                        },
                    }));

                // ACH eCheck uses a minimal processingInformation; Cybersource's
                // pts/v2/payments returns SERVER_ERROR if card-only fields
                // (authorizationOptions / actionList / actionTokenTypes / capture)
                // are sent alongside paymentType.name = "check". secCode "WEB" is
                // the standard online-consumer-initiated SEC code for ACH debits.
                let processing_information = ProcessingInformation {
                    action_list: None,
                    action_token_types: None,
                    authorization_options: None,
                    commerce_indicator: Some(String::from("internet")),
                    capture: None,
                    capture_options: None,
                    payment_solution: None,
                    bank_transfer_options: Some(BankTransferOptions {
                        sec_code: String::from("WEB"),
                    }),
                    // purchaseLevel is card data and is not declared on an eCheck; the line
                    // items and level amounts of orderInformation are still sent.
                    purchase_level: None,
                };

                let client_reference_information = ClientReferenceInformation::from(item);
                let merchant_defined_information = convert_metadata_to_merchant_defined_info(
                    item.router_data
                        .request
                        .metadata
                        .clone()
                        .map(|metadata| metadata.expose()),
                    item.router_data.request.merchant_order_id.clone(),
                );

                Ok(Self {
                    processing_information,
                    payment_information,
                    order_information,
                    client_reference_information,
                    consumer_authentication_information: None,
                    merchant_defined_information,
                    merchant_information: build_merchant_information(
                        item.router_data.request.billing_descriptor.as_ref(),
                    ),
                    token_information: None,
                })
            }
            payment_method_data::BankDebitData::SepaBankDebit { .. }
            | payment_method_data::BankDebitData::SepaGuaranteedBankDebit { .. }
            | payment_method_data::BankDebitData::BecsBankDebit { .. }
            | payment_method_data::BankDebitData::BacsBankDebit { .. }
            | payment_method_data::BankDebitData::EftBankDebit { .. } => {
                Err(error_stack::report!(IntegrationError::NotSupported {
                    message: domain_types::utils::get_unimplemented_payment_method_error_message(
                        "Cybersource",
                    ),
                    connector: "Cybersource",
                    context: Default::default(),
                }))
            }
        }
    }
}
