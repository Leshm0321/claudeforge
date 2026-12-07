import { effect, Image, mount, Scroll, signal, Text, View, type JSX } from "nsh";
import { currentWindow, isAvailable, Tray } from "nsh/desktop";
import { ForgeBridge } from "claudeforge/native";
import iconAsset from "./assets/icon.png";

interface DiagItem {
  key: string;
  label: string;
  ok: boolean;
  status?: "ok" | "warn" | "unverified" | "error";
  detail: string;
}

interface MacosCodeSignInfo {
  targetPath: string;
  identifier?: string | null;
  teamIdentifier?: string | null;
  signatureKind: string;
  authorities: string[];
  cdhash?: string | null;
  summary: string;
}

interface RunningAppBundle {
  pid: number;
  bundlePath: string;
  executablePath: string;
  codeSign?: MacosCodeSignInfo | null;
}

interface EnvDiagnosis {
  os: string;
  arch: string;
  installDir: string;
  asarPath: string;
  installedVersion: string | null;
  asarExists: boolean;
  isPatched: boolean;
  developerModeEnabled: boolean | null;
  declaredLocales: string[];
  currentClaudeLocale: string | null;
  targetCodeSign?: MacosCodeSignInfo | null;
  runningApps?: RunningAppBundle[];
  checks: DiagItem[];
  logVerify: {
    chicagoEnabled: boolean;
    teachModeDetected: boolean;
    computerToolCount: number;
    browserToolCount: number;
    summary: string;
  };
}

interface ReleaseInfo {
  version: string;
  filename: string;
  downloadUrl: string;
  source: string;
  error?: string;
}

interface ReleaseCatalogItem {
  version: string;
  channel: string;
  channelLabel: string;
  pubDate?: string | null;
  downloadUrl?: string | null;
  filename?: string | null;
  sha256?: string | null;
  source: string;
}

interface BackupRecord {
  version: string;
  createdAt: string;
  asarSha256: string;
  asarSize: number;
  dir: string;
}

interface RecipeManifest {
  recipeVersion: string;
  description: string;
  patches: { id: string; name: string; feature: string; variants: { id: string }[] }[];
}

interface ForgeConfig {
  scheduleEnabled: boolean;
  checkIntervalHours: number;
  autoPolicy: "notify_only" | "download_only" | "auto_build";
  proxyUrl: string | null;
  claudeLocale: string | null;
  lastCheckAt: string | null;
  lastRemoteVersion: string | null;
  lastBuildAt: string | null;
}

interface SchedulerSnapshot {
  running: boolean;
  checking: boolean;
  lastRunAt: string | null;
  nextCheckAt: string | null;
  pendingUpdateVersion: string | null;
  lastMessage: string;
  recentEvents: { timestamp: string; level: string; message: string }[];
}

interface JobSnapshot {
  running: boolean;
  kind: string;
  success: boolean | null;
  summary: string;
  error: string | null;
  latestRelease: ReleaseInfo | null;
  releaseCatalog: ReleaseCatalogItem[];
  logs: string[];
}

type TabId = "dashboard" | "scheduler" | "recipes" | "diagnostics";
type Tone = "neutral" | "success" | "warn" | "danger";

const THEME = {
  canvas: "#F6F4EF",
  card: "#FFFFFF",
  cardSubtle: "#FAF8F4",
  border: "#E7E2D8",
  sidebar: "#1B1917",
  sidebarHover: "#292524",
  sidebarActive: "#2F2A27",
  ink: "#1C1917",
  inkMuted: "#57534E",
  inkSoft: "#78716C",
  accent: "#D97757",
  accentHover: "#C66546",
  accentActive: "#B45335",
  terminalBg: "#181614",
  terminalBorder: "#2E2A26",
  terminalText: "#E7E5E4",
};

function safeParse<T>(raw: string, fallback: T): T {
  try {
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

function StatusPill(props: { label: string; tone?: Tone }) {
  const tone = props.tone ?? "neutral";
  const palette =
    tone === "success"
      ? { bg: "#ECFDF5", border: "#A7F3D0", fg: "#047857" }
      : tone === "warn"
        ? { bg: "#FFFBEB", border: "#FDE68A", fg: "#B45309" }
        : tone === "danger"
          ? { bg: "#FEF2F2", border: "#FECACA", fg: "#B91C1C" }
          : { bg: "#F3F0EA", border: "#E7E2D8", fg: "#57534E" };

  return (
    <View
      style={{
        alignSelf: "flex-start",
        paddingTop: 3,
        paddingBottom: 3,
        paddingLeft: 8,
        paddingRight: 8,
        borderRadius: 999,
        borderWidth: 1,
        borderColor: palette.border,
        backgroundColor: palette.bg,
      }}
    >
      <Text style={{ fontSize: 11, fontWeight: "600", color: palette.fg }}>{props.label}</Text>
    </View>
  );
}

function ActionButton(props: {
  label: string;
  variant?: "primary" | "secondary" | "danger" | "ghost";
  compact?: boolean;
  onPress: () => void;
}) {
  const variant = props.variant ?? "secondary";
  const baseStyle =
    variant === "primary"
      ? {
          bg: THEME.accent,
          hover: THEME.accentHover,
          active: THEME.accentActive,
          fg: "#FFFFFF",
          border: THEME.accent,
        }
      : variant === "danger"
        ? {
            bg: "#DC2626",
            hover: "#B91C1C",
            active: "#991B1B",
            fg: "#FFFFFF",
            border: "#DC2626",
          }
        : variant === "ghost"
          ? {
              bg: "transparent",
              hover: "#292524",
              active: "#1C1917",
              fg: "#D6D3D1",
              border: "#3F3A36",
            }
          : {
              bg: "#FFFFFF",
              hover: "#F5F2EB",
              active: "#EAE4D8",
              fg: THEME.ink,
              border: THEME.border,
            };

  return (
    <View
      onPress={props.onPress}
      style={{
        paddingTop: props.compact ? 5 : 8,
        paddingBottom: props.compact ? 5 : 8,
        paddingLeft: props.compact ? 10 : 13,
        paddingRight: props.compact ? 10 : 13,
        borderRadius: 8,
        borderCurve: "continuous",
        borderWidth: 1,
        borderColor: baseStyle.border,
        backgroundColor: baseStyle.bg,
        cursor: "pointer",
        transitionProperty: "background-color, transform, opacity",
        transitionDuration: "140ms",
        transitionTimingFunction: "ease-out",
      }}
      hoverStyle={{ backgroundColor: baseStyle.hover }}
      activeStyle={{ backgroundColor: baseStyle.active, transform: [{ scale: 0.98 }] }}
    >
      <Text style={{ fontSize: props.compact ? 11 : 12, fontWeight: "600", color: baseStyle.fg }}>
        {props.label}
      </Text>
    </View>
  );
}

function Card(props: { children?: JSX.Element; gap?: number; padding?: number }) {
  return (
    <View
      style={{
        padding: props.padding ?? 14,
        borderRadius: 12,
        borderCurve: "continuous",
        backgroundColor: THEME.card,
        borderWidth: 1,
        borderColor: THEME.border,
        boxShadow: "0 1px 3px rgba(28, 25, 23, 0.06)",
        gap: props.gap ?? 10,
      }}
    >
      {props.children}
    </View>
  );
}

function App() {
  if (isAvailable) {
    try {
      const win = currentWindow();
      win.set({ title: "ClaudeForge", minSize: { width: 680, height: 460 } });
      win.setBounds({ size: { width: 760, height: 520 } });
      win.center();
    } catch {
      // Headless runner or platform without desktop window
    }
  }

  const tab = signal<TabId>("dashboard");
  const diag = signal<EnvDiagnosis>({
    os: "windows",
    arch: "x86_64",
    installDir: "",
    asarPath: "",
    installedVersion: "检测中...",
    asarExists: false,
    isPatched: false,
    developerModeEnabled: null,
    declaredLocales: ["en-US", "de-DE", "es-ES", "es-419", "fr-FR", "hi-IN", "id-ID", "it-IT", "ja-JP", "ko-KR", "pt-BR"],
    currentClaudeLocale: null,
    checks: [],
    logVerify: {
      chicagoEnabled: false,
      teachModeDetected: false,
      computerToolCount: 0,
      browserToolCount: 0,
      summary: "正在检测本机环境...",
    },
  });
  const config = signal<ForgeConfig>(
    safeParse<ForgeConfig>(ForgeBridge.getConfigJson(), {
      scheduleEnabled: true,
      checkIntervalHours: 12,
      autoPolicy: "notify_only",
      proxyUrl: null,
      claudeLocale: null,
      lastCheckAt: null,
      lastRemoteVersion: null,
      lastBuildAt: null,
    }),
  );
  const recipe = signal<RecipeManifest>(
    safeParse<RecipeManifest>(ForgeBridge.recipeJson(), {
      recipeVersion: "unknown",
      description: "",
      patches: [],
    }),
  );
  const backups = signal<BackupRecord[]>([]);
  const latestRelease = signal<ReleaseInfo | null>(null);
  const releaseCatalog = signal<ReleaseCatalogItem[]>([]);
  const selectedVersion = signal<string>("");
  const showAllArchive = signal<boolean>(false);
  const daemonState = signal<SchedulerSnapshot>(
    safeParse<SchedulerSnapshot>(ForgeBridge.schedulerStatusJson(), {
      running: false,
      checking: false,
      lastRunAt: null,
      nextCheckAt: null,
      pendingUpdateVersion: null,
      lastMessage: "守护线程尚未启动",
      recentEvents: [],
    }),
  );
  const banner = signal<{ text: string; tone: Tone }>({
    text: "就绪：可执行官网版本检查或本地一键构建",
    tone: "neutral",
  });
  const logs = signal<string[]>(["[ClaudeForge] 原生 Rust 核心引擎已加载"]);
  const jobRunning = signal<boolean>(false);
  let pollTimer: number | undefined;
  let lastJobTail = "";

  const refreshDaemon = () => {
    daemonState.set(safeParse(ForgeBridge.schedulerStatusJson(), daemonState()));
  };

  const toggleDaemon = () => {
    const next = daemonState().running
      ? ForgeBridge.schedulerStopJson()
      : ForgeBridge.schedulerStartJson();
    daemonState.set(safeParse(next, daemonState()));
    banner.set({
      text: daemonState().running ? "后台定时轮询守护线程已启动" : "后台定时轮询守护线程已停止",
      tone: daemonState().running ? "success" : "neutral",
    });
  };

  const triggerDaemonNow = () => {
    daemonState.set(safeParse(ForgeBridge.schedulerTriggerJson(), daemonState()));
    banner.set({ text: "已唤醒后台守护线程执行立即检查", tone: "neutral" });
  };

  const refreshAll = () => {
    diag.set(safeParse(ForgeBridge.diagnoseJson(), diag()));
    backups.set(safeParse(ForgeBridge.listBackupsJson(), []));
    config.set(safeParse(ForgeBridge.getConfigJson(), config()));
  };

  setTimeout(refreshAll, 0);

  const pollJob = () => {
    const snap = safeParse<JobSnapshot>(ForgeBridge.jobStatusJson(), {
      running: false,
      kind: "idle",
      success: null,
      summary: "",
      error: null,
      latestRelease: null,
      releaseCatalog: [],
      logs: [],
    });
    if (snap.logs.length > 0) {
      logs.set(["[ClaudeForge] 原生 Rust 核心引擎已加载", ...snap.logs]);
    }
    if (snap.latestRelease) {
      latestRelease.set(snap.latestRelease);
    }
    if (snap.releaseCatalog && snap.releaseCatalog.length > 0) {
      releaseCatalog.set(snap.releaseCatalog);
      if (!selectedVersion()) {
        selectedVersion.set(snap.releaseCatalog[0].version);
      }
    }
    if (snap.summary && snap.summary !== lastJobTail) {
      lastJobTail = snap.summary;
      banner.set({
        text: snap.summary,
        tone: snap.running ? "neutral" : snap.success ? "success" : "danger",
      });
    }
    if (snap.running) {
      jobRunning.set(true);
      pollTimer = setTimeout(pollJob, 300);
    } else {
      jobRunning.set(false);
      pollTimer = undefined;
      refreshAll();
    }
  };

  const beginJob = (starter: () => string, initialText: string) => {
    if (jobRunning()) {
      banner.set({ text: "已有任务正在运行中，请稍候...", tone: "warn" });
      return;
    }
    if (pollTimer !== undefined) {
      clearTimeout(pollTimer);
      pollTimer = undefined;
    }
    lastJobTail = "";
    jobRunning.set(true);
    banner.set({ text: initialText, tone: "neutral" });
    starter();
    pollJob();
  };

  const handleCheckOfficial = () => {
    beginJob(() => ForgeBridge.startCheckJson(), "正在检查官网最新版本...");
  };

  const handleFetchReleases = () => {
    beginJob(() => ForgeBridge.startListReleasesJson(), "正在从官网拉取版本列表...");
  };

  const handleBuildSelectedVersion = () => {
    const v = selectedVersion();
    if (!v) return;
    beginJob(
      () => ForgeBridge.startBuildVersionJson(v, false),
      `正在拉取并构建官方版本 ${v}...`,
    );
  };

  const handleManualBuild = (fetchOfficial: boolean) => {
    beginJob(
      () => ForgeBridge.startBuildJson(fetchOfficial, "", false, false),
      fetchOfficial ? "正在从官网获取并构建..." : "正在对本地安装执行一键构建...",
    );
  };

  const handleRestore = (version = "") => {
    beginJob(() => ForgeBridge.startRestoreJson(version), "正在从原版备份回滚...");
  };

  const handleSetLocale = (loc: string) => {
    const res = safeParse<{
      success?: boolean;
      claudeLocale?: string | null;
      updatedPaths?: string[];
      error?: string;
    }>(ForgeBridge.setClaudeLocaleJson(loc), { success: false, error: "设置语言异常" });
    if (res.success) {
      const msg = res.claudeLocale
        ? `已将 Claude 语言设为 ${res.claudeLocale}（更新 ${res.updatedPaths?.length ?? 0} 处配置，重启 Claude 生效）`
        : "已恢复跟随系统默认语言（下次构建不再覆盖）";
      banner.set({ text: msg, tone: "success" });
      logs.update((prev) => [...prev.slice(-40), `==> ${msg}`]);
      refreshAll();
    } else {
      banner.set({ text: `设置语言失败: ${res.error ?? "未知错误"}`, tone: "danger" });
    }
  };

  const updateSchedule = (next: Partial<ForgeConfig>) => {
    const cur = { ...config(), ...next };
    const saved = safeParse<ForgeConfig>(
      ForgeBridge.saveConfigJson(
        cur.scheduleEnabled,
        cur.checkIntervalHours,
        cur.autoPolicy,
        cur.proxyUrl ?? "",
      ),
      cur,
    );
    config.set(saved);
    banner.set({ text: "定时检查策略已保存", tone: "success" });
  };

  effect(() => {
    const d = diag();
    Tray.set({
      icon: iconAsset,
      tooltip: `ClaudeForge (${d.installedVersion ?? "未检测"})`,
      menu: [
        { label: "检查官网最新版本", onSelect: handleCheckOfficial },
        { label: "本地一键构建", onSelect: () => handleManualBuild(false) },
        { label: "从官网获取并构建", onSelect: () => handleManualBuild(true) },
        { type: "separator" },
        { role: "quit" },
      ],
    });
  });

  const navItems: { id: TabId; label: string; sub: string }[] = [
    { id: "dashboard", label: "总览仪表盘", sub: "构建与状态" },
    { id: "scheduler", label: "定时检查策略", sub: "轮询与守护" },
    { id: "recipes", label: "补丁规则与备份", sub: "规则与回滚" },
    { id: "diagnostics", label: "环境诊断", sub: "系统与日志" },
  ];

  const bannerColors = () => {
    const t = banner().tone;
    if (t === "success") return { bg: "#ECFDF5", border: "#A7F3D0", fg: "#065F46" };
    if (t === "warn") return { bg: "#FFFBEB", border: "#FDE68A", fg: "#92400E" };
    if (t === "danger") return { bg: "#FEF2F2", border: "#FECACA", fg: "#991B1B" };
    return { bg: "#FFFFFF", border: THEME.border, fg: THEME.inkMuted };
  };

  return (
    <View style={{ flex: 1, flexDirection: "row", backgroundColor: THEME.canvas }}>
      {/* Warm Dark Sidebar */}
      <View
        style={{
          width: 176,
          backgroundColor: THEME.sidebar,
          paddingTop: 16,
          paddingBottom: 14,
          paddingLeft: 12,
          paddingRight: 12,
          justifyContent: "space-between",
        }}
      >
        <View style={{ gap: 14 }}>
          {/* Brand Header */}
          <View style={{ flexDirection: "row", alignItems: "center", gap: 10, paddingLeft: 4 }}>
            <Image
              src={iconAsset}
              style={{ width: 28, height: 28, borderRadius: 7, borderCurve: "continuous" }}
            />
            <View style={{ gap: 1 }}>
              <Text style={{ fontSize: 15, fontWeight: "700", color: "#FAF8F5" }}>ClaudeForge</Text>
              <Text style={{ fontSize: 10, color: "#A8A29E" }}>
                {`${diag().os} · ${diag().arch}`}
              </Text>
            </View>
          </View>

          {/* Navigation */}
          <View style={{ gap: 4 }}>
            {navItems.map((item) => {
              const active = () => tab() === item.id;
              return (
                <View
                  onPress={() => tab.set(item.id)}
                  style={{
                    flexDirection: "row",
                    alignItems: "center",
                    gap: 8,
                    paddingTop: 8,
                    paddingBottom: 8,
                    paddingLeft: 10,
                    paddingRight: 10,
                    borderRadius: 8,
                    borderCurve: "continuous",
                    backgroundColor: active() ? THEME.sidebarActive : "transparent",
                    cursor: "pointer",
                    transitionProperty: "background-color",
                    transitionDuration: "140ms",
                    transitionTimingFunction: "ease-out",
                  }}
                  hoverStyle={{ backgroundColor: active() ? THEME.sidebarActive : THEME.sidebarHover }}
                >
                  <View
                    style={{
                      width: 3,
                      height: 16,
                      borderRadius: 2,
                      backgroundColor: active() ? THEME.accent : "transparent",
                    }}
                  />
                  <View style={{ gap: 1 }}>
                    <Text
                      style={{
                        fontSize: 12,
                        fontWeight: active() ? "600" : "500",
                        color: active() ? "#FAF8F5" : "#D6D3D1",
                      }}
                    >
                      {item.label}
                    </Text>
                    <Text style={{ fontSize: 10, color: "#78716C" }}>{item.sub}</Text>
                  </View>
                </View>
              );
            })}
          </View>
        </View>

        {/* Footer Recipe Badge */}
        <View
          style={{
            padding: 10,
            borderRadius: 8,
            backgroundColor: "#24211E",
            borderWidth: 1,
            borderColor: "#332E2A",
            gap: 2,
          }}
        >
          <Text style={{ fontSize: 10, color: "#A8A29E" }}>规则引擎版本</Text>
          <Text style={{ fontSize: 11, fontWeight: "600", color: "#E7E5E4" }}>
            {recipe().recipeVersion}
          </Text>
        </View>
      </View>

      {/* Scrollable Main Workspace */}
      <Scroll style={{ flex: 1 }} contentStyle={{ padding: 18, gap: 14 }}>
        {/* Status Banner */}
        <View
          style={{
            paddingTop: 9,
            paddingBottom: 9,
            paddingLeft: 12,
            paddingRight: 12,
            borderRadius: 10,
            borderCurve: "continuous",
            backgroundColor: bannerColors().bg,
            borderWidth: 1,
            borderColor: bannerColors().border,
            flexDirection: "row",
            alignItems: "center",
            justifyContent: "space-between",
          }}
        >
          <Text style={{ fontSize: 12, fontWeight: "500", color: bannerColors().fg }}>
            {banner().text}
          </Text>
        </View>

        {tab() === "dashboard" && (
          <View style={{ gap: 12 }}>
            {/* Dual Metric Cards */}
            <View style={{ flexDirection: "row", gap: 12 }}>
              <View style={{ flex: 1 }}>
                <Card gap={6}>
                  <View style={{ flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
                    <Text style={{ fontSize: 11, fontWeight: "600", color: THEME.inkSoft }}>
                      本机 Claude Desktop
                    </Text>
                    <StatusPill
                      label={diag().isPatched ? "已修补" : "原版"}
                      tone={diag().isPatched ? "success" : "warn"}
                    />
                  </View>
                  <Text style={{ fontSize: 20, fontWeight: "700", color: THEME.ink }}>
                    {diag().installedVersion ?? "未检测到"}
                  </Text>
                  <Text style={{ fontSize: 11, color: THEME.inkMuted }}>
                    {diag().isPatched ? "CU / BU 特性开关已注入" : "待部署或执行一键构建"}
                  </Text>
                </Card>
              </View>

              <View style={{ flex: 1 }}>
                <Card gap={6}>
                  <View style={{ flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
                    <Text style={{ fontSize: 11, fontWeight: "600", color: THEME.inkSoft }}>
                      官网最新版本
                    </Text>
                    <StatusPill
                      label={daemonState().running ? "轮询中" : config().scheduleEnabled ? "定时就绪" : "手动"}
                      tone={daemonState().running ? "success" : "neutral"}
                    />
                  </View>
                  <Text style={{ fontSize: 20, fontWeight: "700", color: THEME.ink }}>
                    {latestRelease()?.version ?? config().lastRemoteVersion ?? "待检查"}
                  </Text>
                  <Text style={{ fontSize: 11, color: THEME.inkMuted }}>
                    {config().scheduleEnabled
                      ? `每 ${config().checkIntervalHours} 小时检查一次`
                      : "自动检查已关闭"}
                  </Text>
                </Card>
              </View>
            </View>

            {/* Primary Actions */}
            <Card gap={10}>
              <Text style={{ fontSize: 12, fontWeight: "600", color: THEME.inkMuted }}>构建工作流</Text>
              <View style={{ flexDirection: "row", gap: 8, flexWrap: "wrap" }}>
                <ActionButton label="检查官网更新" variant="primary" onPress={handleCheckOfficial} />
                <ActionButton label="手动构建（本地）" onPress={() => handleManualBuild(false)} />
                <ActionButton label="从官网获取并构建" onPress={() => handleManualBuild(true)} />
                <ActionButton label="一键回滚原版" variant="danger" onPress={() => handleRestore("")} />
              </View>
              {diag().os === "macos" && (
                <View
                  style={{
                    padding: 8,
                    borderRadius: 8,
                    backgroundColor: "#FFFBEB",
                    borderWidth: 1,
                    borderColor: "#FDE68A",
                    gap: 2,
                  }}
                >
                  <Text style={{ fontSize: 11, fontWeight: "600", color: "#92400E" }}>
                    macOS 重签与系统辅助功能提示
                  </Text>
                  <Text style={{ fontSize: 10, color: "#92400E" }}>
                    补丁会重签目标 Claude.app，签名身份与 csreq 将不再匹配官方版；已有辅助功能授权不会保留，重签后请移除旧 Claude 条目并重新添加实际运行的 .app 后以截图验收。
                  </Text>
                </View>
              )}
            </Card>

            {/* Official Version Picker */}
            <Card gap={8}>
              <View style={{ flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
                <Text style={{ fontSize: 12, fontWeight: "600", color: THEME.inkMuted }}>
                  官网版本列表（通道 &amp; 历史归档）
                </Text>
                <ActionButton label="拉取版本列表" compact onPress={handleFetchReleases} />
              </View>
              {releaseCatalog().length === 0 ? (
                <Text style={{ fontSize: 11, color: THEME.inkSoft }}>
                  点击「拉取版本列表」获取官网 Latest / Stable / Staggered 通道及历史归档版本，支持任选版本下载并自动打补丁构建。
                </Text>
              ) : (
                <View style={{ gap: 8 }}>
                  <View style={{ flexDirection: "row", gap: 6, flexWrap: "wrap" }}>
                    {releaseCatalog()
                      .filter((item) => item.channel !== "archive")
                      .map((item) => {
                        const shortCh =
                          item.channel === "latest"
                            ? "Latest"
                            : item.channel === "stable"
                              ? "Stable"
                              : "Staggered";
                        return (
                          <ActionButton
                            label={`${item.version} · ${shortCh}`}
                            compact
                            variant={selectedVersion() === item.version ? "primary" : "secondary"}
                            onPress={() => selectedVersion.set(item.version)}
                          />
                        );
                      })}
                  </View>
                  {releaseCatalog().some((item) => item.channel === "archive") && (
                    <View style={{ flexDirection: "row", gap: 6, flexWrap: "wrap" }}>
                      {releaseCatalog()
                        .filter((item) => item.channel === "archive")
                        .slice(0, showAllArchive() ? 30 : 10)
                        .map((item) => (
                          <ActionButton
                            label={item.version}
                            compact
                            variant={selectedVersion() === item.version ? "primary" : "secondary"}
                            onPress={() => selectedVersion.set(item.version)}
                          />
                        ))}
                      {releaseCatalog().filter((item) => item.channel === "archive").length > 10 && (
                        <ActionButton
                          label={
                            showAllArchive()
                              ? "收起"
                              : `展开更多 (${releaseCatalog().filter((item) => item.channel === "archive").length - 10})`
                          }
                          compact
                          onPress={() => showAllArchive.set(!showAllArchive())}
                        />
                      )}
                    </View>
                  )}
                  {(() => {
                    const sel =
                      releaseCatalog().find((item) => item.version === selectedVersion()) ??
                      releaseCatalog()[0];
                    if (!sel) return null;
                    return (
                      <View
                        style={{
                          paddingTop: 8,
                          paddingBottom: 8,
                          paddingLeft: 10,
                          paddingRight: 10,
                          borderRadius: 8,
                          borderWidth: 1,
                          borderColor: THEME.border,
                          backgroundColor: THEME.cardSubtle,
                          flexDirection: "row",
                          justifyContent: "space-between",
                          alignItems: "center",
                          gap: 8,
                        }}
                      >
                        <View style={{ flex: 1, gap: 2 }}>
                          <Text style={{ fontSize: 11, fontWeight: "600", color: THEME.ink }}>
                            {`${sel.version} · ${sel.channelLabel}${sel.pubDate ? ` (${sel.pubDate})` : ""}`}
                          </Text>
                          <Text style={{ fontSize: 10, color: THEME.inkSoft }}>
                            {`来源: ${sel.source}`}
                          </Text>
                        </View>
                        <ActionButton
                          label={`构建所选版本 (${sel.version})`}
                          variant="primary"
                          compact
                          onPress={handleBuildSelectedVersion}
                        />
                      </View>
                    );
                  })()}
                </View>
              )}
            </Card>

            {/* Claude Resource Language Selector */}
            <Card gap={8}>
              <View style={{ flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
                <Text style={{ fontSize: 12, fontWeight: "600", color: THEME.inkMuted }}>
                  Claude 界面语言（安装包声明的资源语言）
                </Text>
                <StatusPill
                  label={
                    config().claudeLocale
                      ? `锁定 ${config().claudeLocale}`
                      : diag().currentClaudeLocale
                        ? `当前 ${diag().currentClaudeLocale}`
                        : "未配置"
                  }
                  tone={config().claudeLocale ? "success" : "neutral"}
                />
              </View>
              <View style={{ flexDirection: "row", gap: 6, flexWrap: "wrap" }}>
                <ActionButton
                  label="跟随系统"
                  compact
                  variant={!config().claudeLocale ? "primary" : "secondary"}
                  onPress={() => handleSetLocale("")}
                />
                {diag().declaredLocales.map((loc) => (
                  <ActionButton
                    label={loc}
                    compact
                    variant={
                      (config().claudeLocale ?? diag().currentClaudeLocale) === loc
                        ? "primary"
                        : "secondary"
                    }
                    onPress={() => handleSetLocale(loc)}
                  />
                ))}
              </View>
            </Card>

            {/* Dark Terminal Log Console */}
            <View
              style={{
                padding: 12,
                borderRadius: 12,
                borderCurve: "continuous",
                backgroundColor: THEME.terminalBg,
                borderWidth: 1,
                borderColor: THEME.terminalBorder,
                gap: 6,
              }}
            >
              <View style={{ flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
                <View style={{ flexDirection: "row", alignItems: "center", gap: 6 }}>
                  <View
                    style={{
                      width: 7,
                      height: 7,
                      borderRadius: 4,
                      backgroundColor: THEME.accent,
                    }}
                  />
                  <Text style={{ fontSize: 11, fontWeight: "600", color: "#A8A29E" }}>
                    {`实时构建日志 (${logs().length})`}
                  </Text>
                </View>
                <ActionButton
                  label="清空"
                  variant="ghost"
                  compact
                  onPress={() => logs.set(["[ClaudeForge] 日志已清空"])}
                />
              </View>
              <View style={{ gap: 3 }}>
                {logs().slice(-7).map((line) => (
                  <Text
                    style={{
                      fontSize: 11,
                      fontFamily: "Consolas, Menlo, monospace",
                      color: THEME.terminalText,
                    }}
                  >
                    {line}
                  </Text>
                ))}
              </View>
            </View>
          </View>
        )}

        {tab() === "scheduler" && (
          <View style={{ gap: 12 }}>
            <Card gap={12}>
              <Text style={{ fontSize: 15, fontWeight: "700", color: THEME.ink }}>
                定时检查与自动构建策略
              </Text>
              <View style={{ gap: 6 }}>
                <Text style={{ fontSize: 11, fontWeight: "600", color: THEME.inkSoft }}>检查周期</Text>
                <View style={{ flexDirection: "row", gap: 8, flexWrap: "wrap" }}>
                  <ActionButton
                    label={config().scheduleEnabled ? "定时检查：已开启" : "定时检查：已关闭"}
                    variant={config().scheduleEnabled ? "primary" : "secondary"}
                    onPress={() => updateSchedule({ scheduleEnabled: !config().scheduleEnabled })}
                  />
                  <ActionButton
                    label="每 6 小时"
                    variant={config().checkIntervalHours === 6 ? "primary" : "secondary"}
                    onPress={() => updateSchedule({ checkIntervalHours: 6 })}
                  />
                  <ActionButton
                    label="每 12 小时"
                    variant={config().checkIntervalHours === 12 ? "primary" : "secondary"}
                    onPress={() => updateSchedule({ checkIntervalHours: 12 })}
                  />
                  <ActionButton
                    label="每 24 小时"
                    variant={config().checkIntervalHours === 24 ? "primary" : "secondary"}
                    onPress={() => updateSchedule({ checkIntervalHours: 24 })}
                  />
                </View>
              </View>

              <View style={{ gap: 6 }}>
                <Text style={{ fontSize: 11, fontWeight: "600", color: THEME.inkSoft }}>
                  发现新版本后动作
                </Text>
                <View style={{ flexDirection: "row", gap: 8, flexWrap: "wrap" }}>
                  <ActionButton
                    label="发现新版：仅通知"
                    variant={config().autoPolicy === "notify_only" ? "primary" : "secondary"}
                    onPress={() => updateSchedule({ autoPolicy: "notify_only" })}
                  />
                  <ActionButton
                    label="自动下载待确认"
                    variant={config().autoPolicy === "download_only" ? "primary" : "secondary"}
                    onPress={() => updateSchedule({ autoPolicy: "download_only" })}
                  />
                  <ActionButton
                    label="全自动静默构建"
                    variant={config().autoPolicy === "auto_build" ? "primary" : "secondary"}
                    onPress={() => updateSchedule({ autoPolicy: "auto_build" })}
                  />
                </View>
              </View>
            </Card>

            <Card gap={10}>
              <View style={{ flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
                <Text style={{ fontSize: 13, fontWeight: "700", color: THEME.ink }}>
                  后台轮询守护线程
                </Text>
                <StatusPill
                  label={daemonState().running ? "运行中" : "已停止"}
                  tone={daemonState().running ? "success" : "neutral"}
                />
              </View>
              <Text style={{ fontSize: 12, color: THEME.inkMuted }}>{daemonState().lastMessage}</Text>
              <View style={{ flexDirection: "row", gap: 8 }}>
                <ActionButton
                  label={daemonState().running ? "停止守护线程" : "启动守护线程"}
                  variant={daemonState().running ? "danger" : "primary"}
                  onPress={toggleDaemon}
                />
                <ActionButton label="立即唤醒检查" onPress={triggerDaemonNow} />
                <ActionButton label="刷新状态" onPress={refreshDaemon} />
              </View>
            </Card>
          </View>
        )}

        {tab() === "recipes" && (
          <View style={{ gap: 12 }}>
            <Card gap={8}>
              <View style={{ flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
                <Text style={{ fontSize: 14, fontWeight: "700", color: THEME.ink }}>
                  {`当前补丁规则清单 (${recipe().recipeVersion})`}
                </Text>
                <StatusPill label={`${recipe().patches.length} 条规则`} tone="success" />
              </View>
              {recipe().patches.map((p) => (
                <View
                  style={{
                    flexDirection: "row",
                    justifyContent: "space-between",
                    alignItems: "center",
                    paddingTop: 6,
                    paddingBottom: 6,
                    borderBottomWidth: 1,
                    borderColor: "#F2EFE8",
                  }}
                >
                  <Text style={{ fontSize: 12, color: THEME.ink }}>
                    {`${p.id} · ${p.name}`}
                  </Text>
                  <Text style={{ fontSize: 11, color: THEME.inkSoft }}>
                    {`${p.variants.length} 变体`}
                  </Text>
                </View>
              ))}
            </Card>

            <Card gap={8}>
              <Text style={{ fontSize: 14, fontWeight: "700", color: THEME.ink }}>
                {`原版备份库 (${backups().length})`}
              </Text>
              {backups().length === 0 ? (
                <View
                  style={{
                    padding: 14,
                    borderRadius: 8,
                    backgroundColor: THEME.cardSubtle,
                    borderWidth: 1,
                    borderColor: THEME.border,
                    gap: 4,
                  }}
                >
                  <Text style={{ fontSize: 12, fontWeight: "600", color: THEME.ink }}>
                    暂无原版备份存档
                  </Text>
                  <Text style={{ fontSize: 11, color: THEME.inkMuted }}>
                    首次执行「手动构建」或「从官网获取并构建」前，系统会自动按版本号隔离保存原版 app.asar 与 claude.exe，确保随时可无损回滚。
                  </Text>
                </View>
              ) : (
                backups().map((b) => (
                  <View
                    style={{
                      flexDirection: "row",
                      justifyContent: "space-between",
                      alignItems: "center",
                      padding: 8,
                      borderRadius: 8,
                      backgroundColor: THEME.cardSubtle,
                      borderWidth: 1,
                      borderColor: THEME.border,
                    }}
                  >
                    <View style={{ gap: 2 }}>
                      <Text style={{ fontSize: 12, fontWeight: "600", color: THEME.ink }}>
                        {b.version}
                      </Text>
                      <Text style={{ fontSize: 11, color: THEME.inkSoft }}>
                        {`${Math.round(b.asarSize / 1024 / 1024)} MB · SHA256 ${b.asarSha256.slice(0, 12)}...`}
                      </Text>
                    </View>
                    <ActionButton label="回滚此版本" compact onPress={() => handleRestore(b.version)} />
                  </View>
                ))
              )}
            </Card>
          </View>
        )}

        {tab() === "diagnostics" && (
          <Card gap={10}>
            <View style={{ flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
              <Text style={{ fontSize: 15, fontWeight: "700", color: THEME.ink }}>本机环境诊断</Text>
              <ActionButton label="刷新体检" compact onPress={refreshAll} />
            </View>
            {diag().checks.map((c) => {
              const st = c.status ?? (c.ok ? "ok" : "warn");
              const pillLabel =
                st === "ok"
                  ? "正常"
                  : st === "unverified"
                    ? "未验证"
                    : st === "error"
                      ? "异常"
                      : "待处理";
              const pillTone: Tone =
                st === "ok"
                  ? "success"
                  : st === "unverified"
                    ? "neutral"
                    : st === "error"
                      ? "danger"
                      : "warn";
              return (
                <View
                  style={{
                    padding: 10,
                    borderRadius: 8,
                    backgroundColor: THEME.cardSubtle,
                    borderWidth: 1,
                    borderColor: THEME.border,
                    gap: 4,
                  }}
                >
                  <View style={{ flexDirection: "row", justifyContent: "space-between", alignItems: "center" }}>
                    <Text style={{ fontSize: 12, fontWeight: "600", color: THEME.ink }}>{c.label}</Text>
                    <StatusPill label={pillLabel} tone={pillTone} />
                  </View>
                  <Text style={{ fontSize: 11, color: THEME.inkMuted }}>{c.detail}</Text>
                </View>
              );
            })}
          </Card>
        )}
      </Scroll>
    </View>
  );
}

mount(App);
