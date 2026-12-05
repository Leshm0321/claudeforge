import { expect, open, test } from "nsh/test";

test("renders ClaudeForge dashboard and switches tabs", async () => {
  const app = await open("./App.tsx");
  expect(app.texts()).toContain("ClaudeForge");
  expect(app.texts()).toContain("总览仪表盘");
  await app.press("定时检查策略");
  expect(app.texts()).toContain("定时检查与自动构建策略");
  await app.press("环境诊断");
  expect(app.texts()).toContain("本机环境诊断");
});
