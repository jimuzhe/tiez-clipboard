// Must load before `prismjs`: on its own, Prism highlights every
// `code[class*="language-"]` on the page when it loads. TieZ only asks it for
// tokens, so it is put in manual mode first.
(globalThis as { Prism?: unknown }).Prism = { manual: true, disableWorkerMessageHandler: true };

export {};
