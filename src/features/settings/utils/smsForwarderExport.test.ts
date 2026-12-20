import { describe, expect, it } from "vitest";
import { buildSmsForwarderConfig } from "./smsForwarderExport";

describe("buildSmsForwarderConfig", () => {
    it("builds an importable SmsForwarder clone config", () => {
        const parsed = JSON.parse(
            buildSmsForwarderConfig({
                server: "broker-cn.emqx.io",
                port: "8883",
                topic: "tiez/abc123",
                ssl: true,
            }),
        );
        expect(parsed.version_code).toBe(100055);
        expect(parsed.settings).toContain("enable_sms");
        expect(parsed.sender_list).toHaveLength(1);
        const sender = parsed.sender_list[0];
        expect(sender.type).toBe(15);
        const setting = JSON.parse(sender.jsonSetting);
        expect(setting).toMatchObject({
            method: "MQTT",
            address: "broker-cn.emqx.io",
            port: 8883,
            uriType: "ssl",
            inMessageTopic: "tiez/abc123",
            outMessageTopic: "tiez/abc123",
        });
        const rule = parsed.rule_list[0];
        expect(rule).toMatchObject({
            type: "sms",
            filed: "msg_content",
            check: "contain",
            value: "验证码",
            regexReplace: "^.*?(\\d{4,6}).*$===$1",
            senderId: sender.id,
        });
        expect(rule.senderList[0].id).toBe(sender.id);
    });

    it("uses tcp when ssl is off", () => {
        const parsed = JSON.parse(
            buildSmsForwarderConfig({
                server: "broker-cn.emqx.io",
                port: "1883",
                topic: "tiez/x",
                ssl: false,
            }),
        );
        expect(JSON.parse(parsed.sender_list[0].jsonSetting).uriType).toBe("tcp");
    });
});
