import type { components } from "./schema";
import { request } from "./client";

export type InstanceModel = components["schemas"]["InstanceModelJson"];
export type ModelSource = components["schemas"]["ModelSourceJson"];
export type ModelSettingsBody = components["schemas"]["ModelSettingsBody"];
export type ModelTestBody = components["schemas"]["ModelTestBody"];
export type ModelTestResult = components["schemas"]["ModelTestJson"];

const MODEL_PATH = "/admin/v1/instance/model";

export function getInstanceModel(): Promise<InstanceModel> {
    return request<InstanceModel>(MODEL_PATH);
}

export function saveInstanceModel(body: ModelSettingsBody): Promise<InstanceModel> {
    return request<InstanceModel>(MODEL_PATH, {
        method: "PUT",
        body: JSON.stringify(body),
    });
}

export function testInstanceModel(body: ModelTestBody): Promise<ModelTestResult> {
    return request<ModelTestResult>(`${MODEL_PATH}/test`, {
        method: "POST",
        body: JSON.stringify(body),
    });
}

export function modelConfigured(model: InstanceModel | null): boolean {
    if (model === null) return false;
    const { url_base, model: name, has_key } = model.effective;
    return url_base.trim() !== "" && name.trim() !== "" && has_key;
}
