// Builds an SmsForwarder (pppscn/SmsForwarder) offline-clone config file
// ("SmsForwarder.json", imported via 客户端 → 一键换新机 → 离线模式 → 导入,
// read from the phone's Downloads folder). Format verified against the
// official source: entity/CloneInfo.kt, database/entity/{Sender,Rule}.kt,
// entity/setting/SocketSetting.kt, utils/HttpServerUtils.kt (restoreSettings).
//
// Caveats baked into the format:
// - version_code must match the installed app (compareVersion): the current
//   official release v3.5.0 is code 55 (abi prefix 1 = universal), and it
//   also accepts 54. A future 3.5.1 (code 56) will reject this file.
// - Import overwrites ALL senders/rules on the phone and clears its logs.
// - `settings` is a Java-serialized HashMap (URL-encoded), the app's own
//   SharedPreference export format; the constant below is
//   {"enable_sms": true} so SMS forwarding is on after import.

export interface SmsForwarderMqttConfig {
    server: string;
    port: string;
    topic: string;
    username?: string;
    password?: string;
    /** true when TieZ connects via mqtts:// (TLS) */
    ssl: boolean;
}

export const SMSFORWARDER_RELEASES_URL =
    "https://github.com/pppscn/SmsForwarder/releases";

// Java-serialized java.util.HashMap<String, Boolean> {"enable_sms": true},
// URL-encoded exactly as SmsForwarder's SharedPreference.serialize does.
const SETTINGS_ENABLE_SMS =
    "%AC%ED%00%05sr%00%11java.util.HashMap%05%07%DA%C1%C3%16%60%D1%03%00%02F%00%0AloadFactorI%00%09thresholdxr%00%15java.util.AbstractMapc%10p%892%E6_%81%02%00%00xp%3F%40%00%00%00%00%00%0Cw%08%00%00%00%10%00%00%00%01t%00%0Aenable_smssr%00%11java.lang.Boolean%CD%20r%80%D5%9C%FA%EE%02%00%01Z%00%05valuexp%01x";

const TYPE_SOCKET = 15; // utils/Constants.kt TYPE_SOCKET

export function buildSmsForwarderConfig(cfg: SmsForwarderMqttConfig): string {
    const sender = {
        id: 1,
        type: TYPE_SOCKET,
        name: "TieZ验证码",
        jsonSetting: JSON.stringify({
            method: "MQTT",
            address: cfg.server.trim(),
            port: Number.parseInt(cfg.port, 10) || 8883,
            msgTemplate: "",
            secret: "",
            response: "",
            username: cfg.username ?? "",
            password: cfg.password ?? "",
            inCharset: "",
            outCharset: "",
            inMessageTopic: cfg.topic.trim(),
            outMessageTopic: cfg.topic.trim(),
            uriType: cfg.ssl ? "ssl" : "tcp",
            path: "",
            clientId: "",
            qos: 0,
            retained: false,
        }),
        status: 1,
        time: new Date().toISOString(),
    };
    const rule = {
        id: 1,
        type: "sms",
        filed: "msg_content",
        check: "contain",
        value: "验证码",
        senderId: 1,
        smsTemplate: "",
        regexReplace: "^.*?(\\d{4,6}).*$===$1",
        simSlot: "ALL",
        status: 1,
        time: new Date().toISOString(),
        senderList: [sender],
        senderLogic: "ALL",
        silentPeriodStart: 0,
        silentPeriodEnd: 0,
        silentDayOfWeek: "",
        title: "验证码同步到TieZ",
    };
    return JSON.stringify(
        {
            version_code: 100055,
            version_name: "3.5.0",
            settings: SETTINGS_ENABLE_SMS,
            sender_list: [sender],
            rule_list: [rule],
            frpc_list: [],
            task_list: [],
        },
        null,
        2,
    );
}
