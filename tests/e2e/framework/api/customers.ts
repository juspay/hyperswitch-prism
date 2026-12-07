import type { Json, JsonObject } from "../json.js";
import type { TestMerchant } from "../setup/merchant.js";
import { HyperswitchClient, stringField } from "./client.js";

type CustomerResponse = Json & { customer_id: string };

export class CustomersApi {
  constructor(
    private readonly hs: HyperswitchClient,
    private readonly merchant: TestMerchant,
  ) {}

  async createCustomer(request: JsonObject): Promise<CustomerResponse> {
    return customerResponse(
      await this.hs.call("POST", "/customers", this.merchant.apiKey, request),
    );
  }

  async retrieveCustomer(customerId: string): Promise<CustomerResponse> {
    return customerResponse(
      await this.hs.call(
        "GET",
        `/customers/${encodeURIComponent(customerId)}`,
        this.merchant.apiKey,
      ),
    );
  }
}

function customerResponse(response: Json): CustomerResponse {
  return { ...response, customer_id: stringField(response, "customer_id") };
}
