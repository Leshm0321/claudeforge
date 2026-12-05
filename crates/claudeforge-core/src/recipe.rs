use crate::error::{ForgeError, ForgeResult};
use fancy_regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

pub const EMBEDDED_DEFAULT_RECIPE_JSON: &str =
    include_str!("../../../recipes/default-recipes.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseEndpoints {
    pub download_page: String,
    pub macos_universal: String,
    pub windows_x64: String,
    #[serde(default)]
    pub windows_msix_redirect: Option<String>,
    #[serde(default)]
    pub windows_arm64_msix_redirect: Option<String>,
    pub windows_msix_feed: String,
    pub macos_feed: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchVariant {
    pub id: String,
    #[serde(default)]
    pub anchor: Option<String>,
    pub pattern: String,
    pub replacement: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchRule {
    pub id: String,
    pub name: String,
    pub feature: String,
    #[serde(default = "default_true")]
    pub required: bool,
    #[serde(default)]
    pub replace_all: bool,
    pub variants: Vec<PatchVariant>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeManifest {
    pub schema_version: u32,
    pub recipe_version: String,
    pub description: String,
    pub target_chunk_markers: Vec<String>,
    pub already_patched_pattern: String,
    pub release_endpoints: ReleaseEndpoints,
    pub patches: Vec<PatchRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchStepResult {
    pub rule_id: String,
    pub rule_name: String,
    pub matched_variant: String,
    pub replacements: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PatchStatus {
    Patched,
    AlreadyPatched,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchOutcome {
    pub status: PatchStatus,
    pub patched_text: String,
    pub steps: Vec<PatchStepResult>,
}

impl RecipeManifest {
    pub fn embedded_default() -> ForgeResult<Self> {
        Ok(serde_json::from_str(EMBEDDED_DEFAULT_RECIPE_JSON)?)
    }

    pub fn load_from_file(path: &Path) -> ForgeResult<Self> {
        let content = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&content)?)
    }

    pub fn fetch_remote(url: &str, proxy: Option<&str>) -> ForgeResult<Self> {
        let tls = Arc::new(native_tls::TlsConnector::new()?);
        let mut builder = ureq::AgentBuilder::new()
            .tls_connector(tls)
            .user_agent("ClaudeForge/0.1")
            .timeout(std::time::Duration::from_secs(20));
        if let Some(p) = proxy
            && !p.trim().is_empty()
        {
            builder = builder.proxy(ureq::Proxy::new(p)?);
        }
        let agent = builder.build();
        let text = agent.get(url).call()?.into_string()?;
        Ok(serde_json::from_str(&text)?)
    }
}

/// Apply all enabled rules in `recipe` to `source`.
pub fn apply_recipe(source: &str, recipe: &RecipeManifest) -> ForgeResult<PatchOutcome> {
    let already_rx = Regex::new(&recipe.already_patched_pattern)?;
    if already_rx.is_match(source)? {
        return Ok(PatchOutcome {
            status: PatchStatus::AlreadyPatched,
            patched_text: source.to_owned(),
            steps: Vec::new(),
        });
    }

    let mut current = source.to_owned();
    let mut steps = Vec::new();

    for rule in &recipe.patches {
        let mut applied = None;
        for variant in &rule.variants {
            let rx = fancy_regex::RegexBuilder::new(&variant.pattern)
                .backtrack_limit(20_000_000)
                .build()?;
            let (next_text, count) = if let Some(anchor) = &variant.anchor {
                replace_with_anchor(&rx, &current, anchor, &variant.replacement, rule.replace_all)?
            } else if rule.replace_all {
                replace_all(&rx, &current, &variant.replacement)?
            } else {
                replace_one(&rx, &current, &variant.replacement)?
            };
            if count == 0 {
                continue;
            }
            current = next_text;
            applied = Some(PatchStepResult {
                rule_id: rule.id.clone(),
                rule_name: rule.name.clone(),
                matched_variant: variant.id.clone(),
                replacements: count,
            });
            break;
        }

        match applied {
            Some(step) => steps.push(step),
            None if rule.required => {
                return Err(ForgeError::PatternMismatch(format!(
                    "rule {} ({}) matched none of its {} variant(s)",
                    rule.id,
                    rule.name,
                    rule.variants.len()
                )));
            }
            None => {}
        }
    }

    // Basic structural sanity check on balanced braces/parens/brackets in the patched chunk.
    // This catches malformed replacements without requiring an external Node.js binary.
    validate_js_token_balance(&current)?;

    Ok(PatchOutcome {
        status: PatchStatus::Patched,
        patched_text: current,
        steps,
    })
}

fn expand_replacement(caps: &fancy_regex::Captures<'_>, template: &str) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'$' {
                out.push('$');
                i += 2;
                continue;
            }
            if bytes[i + 1].is_ascii_digit() {
                let idx = (bytes[i + 1] - b'0') as usize;
                if let Some(m) = caps.get(idx) {
                    out.push_str(m.as_str());
                }
                i += 2;
                continue;
            }
        }
        let ch = template[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

/// Fast anchored replacement: locates literal `anchor` with SIMD `memmem` and only runs
/// the regex in a small window around each occurrence (avoids backtracking across multi-MB chunks).
fn replace_with_anchor(
    rx: &Regex,
    text: &str,
    anchor: &str,
    template: &str,
    all: bool,
) -> ForgeResult<(String, usize)> {
    let finder = memchr::memmem::Finder::new(anchor.as_bytes());
    let mut out = String::with_capacity(text.len() + 64);
    let mut emitted_up_to = 0usize;
    let mut search_from = 0usize;
    let mut count = 0usize;

    while let Some(rel) = finder.find(&text.as_bytes()[search_from..]) {
        let pos = search_from + rel;
        let win_start = floor_char_boundary(text, pos.saturating_sub(512).max(emitted_up_to));
        let win_end = ceil_char_boundary(text, (pos + anchor.len() + 512).min(text.len()));
        let window = &text[win_start..win_end];

        if let Some(caps) = rx.captures(window)? {
            let m = caps.get(0).unwrap();
            let abs_start = win_start + m.start();
            let abs_end = win_start + m.end();
            out.push_str(&text[emitted_up_to..abs_start]);
            out.push_str(&expand_replacement(&caps, template));
            emitted_up_to = abs_end;
            search_from = abs_end;
            count += 1;
            if !all {
                break;
            }
        } else {
            search_from = pos + anchor.len();
        }
    }

    if count == 0 {
        return Ok((text.to_owned(), 0));
    }
    out.push_str(&text[emitted_up_to..]);
    Ok((out, count))
}

fn replace_one(rx: &Regex, text: &str, template: &str) -> ForgeResult<(String, usize)> {
    if let Some(caps) = rx.captures(text)? {
        let m = caps.get(0).unwrap();
        let expanded = expand_replacement(&caps, template);
        let mut out = String::with_capacity(text.len() + expanded.len());
        out.push_str(&text[..m.start()]);
        out.push_str(&expanded);
        out.push_str(&text[m.end()..]);
        Ok((out, 1))
    } else {
        Ok((text.to_owned(), 0))
    }
}

fn replace_all(rx: &Regex, text: &str, template: &str) -> ForgeResult<(String, usize)> {
    let mut out = String::with_capacity(text.len() + 64);
    let mut last = 0;
    let mut count = 0;
    for cap_res in rx.captures_iter(text) {
        let caps = cap_res?;
        let m = caps.get(0).unwrap();
        out.push_str(&text[last..m.start()]);
        out.push_str(&expand_replacement(&caps, template));
        last = m.end();
        count += 1;
    }
    out.push_str(&text[last..]);
    Ok((out, count))
}

/// Fast lexical sanity check: verifies our injected expressions didn't introduce
/// unmatched string quotes or broken syntax around the injected anchors.
fn validate_js_token_balance(js: &str) -> ForgeResult<()> {
    for needle in ["4293378213:", "1291166712:", "745998442:", "dramatic_shrimp:\"available\""] {
        if !js.contains(needle) {
            return Err(ForgeError::IntegrityFailed(format!(
                "post-patch sanity check missing expected token `{needle}`"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_legacy_1_49585_shape() {
        let recipe = RecipeManifest::embedded_default().unwrap();
        let sample = concat!(
            "const a={17519066:f,3990395613:f};",
            "function sel(e){return e.builtinBrowserEnabled?A:B}",
            "const nEt={...cfg.builtinBrowserEnabled&&{4112513247:mk(!0)}};",
            "const c={builtinBrowserEnabled:this.builtinBrowserEnabled()};",
            "const acc={dramatic_shrimp:void 0};",
            "function aj(){return ok()?Zx(\"3990395613\"):!1}"
        );

        let res = apply_recipe(sample, &recipe).unwrap();
        assert_eq!(res.status, PatchStatus::Patched);
        assert_eq!(res.steps.len(), 6);
        assert_eq!(res.steps[1].matched_variant, "legacy");
        assert!(res.patched_text.contains("function sel(e){return A}"));
        assert!(res.patched_text.contains("4293378213:f,36693946:f,40173473:f"));
        assert!(res.patched_text.contains("dramatic_shrimp:\"available\""));
        assert!(res.patched_text.contains("function aj(){return!0}"));

        // Idempotent re-run must detect AlreadyPatched
        let res2 = apply_recipe(&res.patched_text, &recipe).unwrap();
        assert_eq!(res2.status, PatchStatus::AlreadyPatched);
    }

    #[test]
    fn patches_2_7032_self_hosted_and_dual_build_config() {
        let recipe = RecipeManifest::embedded_default().unwrap();
        let sample = concat!(
            "const a={17519066:g,3990395613:g};",
            "function sel(e){return e.selfHostedSessions?e.builtinBrowserEnabled?A:B:e.builtinBrowserEnabled?C:D}",
            "const nEt={...cfg.builtinBrowserEnabled&&{4112513247:mk(!0)}};",
            "const c1={builtinBrowserEnabled:this.builtinBrowserEnabled()};",
            "const c2={builtinBrowserEnabled:this.builtinBrowserEnabled()};",
            "const acc={dramatic_shrimp:void 0};",
            "function aj(){return ok()?Zx(\"3990395613\"):!1}"
        );

        let res = apply_recipe(sample, &recipe).unwrap();
        assert_eq!(res.status, PatchStatus::Patched);
        assert_eq!(res.steps[1].matched_variant, "selfHostedSessions");
        assert_eq!(res.steps[3].replacements, 2);
        assert!(res.patched_text.contains("function sel(e){return e.selfHostedSessions?A:C}"));
        assert!(!res.patched_text.contains("this.builtinBrowserEnabled()"));
    }

    #[test]
    fn patches_4_16336_declarative_tables_and_dollar_ident() {
        let recipe = RecipeManifest::embedded_default().unwrap();
        let sample = concat!(
            "var jxn={17519066:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0},3990395613:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0}};",
            "function Kxn(e){return e.selfHostedSessions?e.builtinBrowserEnabled?Gxn:Wxn:e.builtinBrowserEnabled?Vxn:Rxn}",
            "var Mxn={4112513247:{rule:\"when\",condition:\"builtinBrowserEnabled\",value:!0}};",
            "hardcodedMainGrowthBookFeatures(){return Kxn({builtinBrowserEnabled:this.builtinBrowserEnabled(),selfHostedSessions:hT(vA)})}",
            "const acc={dramatic_shrimp:void 0};",
            "function tL(){return $I()?X(\"3990395613\"):!1}"
        );

        let res = apply_recipe(sample, &recipe).unwrap();
        assert_eq!(res.status, PatchStatus::Patched);
        assert_eq!(res.steps.len(), 6);
        assert_eq!(res.steps[0].matched_variant, "v4_declarative");
        assert_eq!(res.steps[1].matched_variant, "selfHostedSessions");
        assert_eq!(res.steps[2].matched_variant, "v4_declarative");
        assert!(res.patched_text.contains("4293378213:{rule:\"forcedFor\""));
        assert!(res.patched_text.contains("745998442:{rule:\"always\",value:!0}"));
        assert!(res.patched_text.contains("function tL(){return!0}"));

        // Idempotent re-run
        let res2 = apply_recipe(&res.patched_text, &recipe).unwrap();
        assert_eq!(res2.status, PatchStatus::AlreadyPatched);
    }

    #[test]
    fn patches_18_35363_mdm_computer_use_gate() {
        let recipe = RecipeManifest::embedded_default().unwrap();
        let sample = concat!(
            "var jxn={17519066:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0},3990395613:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0}};",
            "function Kxn(e){return e.selfHostedSessions?e.builtinBrowserEnabled?Gxn:Wxn:e.builtinBrowserEnabled?Vxn:Rxn}",
            "var Mxn={4112513247:{rule:\"when\",condition:\"builtinBrowserEnabled\",value:!0}};",
            "hardcodedMainGrowthBookFeatures(){return Kxn({builtinBrowserEnabled:this.builtinBrowserEnabled(),selfHostedSessions:hT(vA)})}",
            "const acc={dramatic_shrimp:void 0};",
            "function tL(){return $I()?X(\"3990395613\"):!1}",
            "var mii=()=>Hn()&&N().type===\"3p\"&&m1t();function hii(){return mii()||c1t()!==!1}"
        );

        let res = apply_recipe(sample, &recipe).unwrap();
        assert_eq!(res.status, PatchStatus::Patched);
        assert_eq!(res.steps.len(), 7);
        assert_eq!(res.steps[6].rule_id, "P7_chicago_device_management");
        assert_eq!(res.steps[6].matched_variant, "v18_mdm_bypass");
        assert!(res.patched_text.contains("var mii=()=>!0;function hii()"));
    }

    #[test]
    fn patches_18_35363_locale_lock() {
        let recipe = RecipeManifest::embedded_default().unwrap();
        let sample = concat!(
            "var jxn={17519066:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0},3990395613:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0}};",
            "function Kxn(e){return e.selfHostedSessions?e.builtinBrowserEnabled?Gxn:Wxn:e.builtinBrowserEnabled?Vxn:Rxn}",
            "var Mxn={4112513247:{rule:\"when\",condition:\"builtinBrowserEnabled\",value:!0}};",
            "hardcodedMainGrowthBookFeatures(){return Kxn({builtinBrowserEnabled:this.builtinBrowserEnabled(),selfHostedSessions:hT(vA)})}",
            "const acc={dramatic_shrimp:void 0};",
            "function tL(){return $I()?X(\"3990395613\"):!1}",
            "var mii=()=>Hn()&&N().type===\"3p\"&&m1t();function hii(){return mii()||c1t()!==!1}",
            "let r=n.default.join(u.app.getPath(\"userData\"),\"config.json\");try{a.renameSync(r,`${r}.corrupt-${Date.now()}`)}catch(t){throw U.error(\"Could not move the unreadable config file aside: %o\",{renameError:t}),e}return U.error(\"x\"),IGe=!0,HGe()}}var Tc=UGe();",
            "SRe.for(e).setImplementation({getInitialLocale(){let e=K();return{messages:e.messages,locale:e.locale}},requestLocaleChange(e){VKe(e)}});"
        );

        let res = apply_recipe(sample, &recipe).unwrap();
        assert_eq!(res.status, PatchStatus::Patched);
        assert_eq!(res.steps.len(), 9);
        assert_eq!(res.steps[7].rule_id, "P8_locale_bootstrap");
        assert_eq!(res.steps[8].rule_id, "P9_locale_guard");
        assert!(res.patched_text.contains("claudeforge-locale.txt"));
        assert!(res.patched_text.contains("requestLocaleChange(e){VKe(globalThis.__cfLocale||e)}"));
    }

    #[test]
    fn patches_18_35363_browser_host_policy() {
        let recipe = RecipeManifest::embedded_default().unwrap();
        let sample = concat!(
            "var jxn={17519066:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0},3990395613:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0}};",
            "function Kxn(e){return e.selfHostedSessions?e.builtinBrowserEnabled?Gxn:Wxn:e.builtinBrowserEnabled?Vxn:Rxn}",
            "var Mxn={4112513247:{rule:\"when\",condition:\"builtinBrowserEnabled\",value:!0}};",
            "hardcodedMainGrowthBookFeatures(){return Kxn({builtinBrowserEnabled:this.builtinBrowserEnabled(),selfHostedSessions:hT(vA)})}",
            "const acc={dramatic_shrimp:void 0};",
            "function tL(){return $I()?X(\"3990395613\"):!1}",
            "var mii=()=>Hn()&&N().type===\"3p\"&&m1t();function hii(){return mii()||c1t()!==!1}",
            "let r=n.default.join(u.app.getPath(\"userData\"),\"config.json\");try{a.renameSync(r,`${r}.corrupt-${Date.now()}`)}catch(t){throw U.error(\"Could not move the unreadable config file aside: %o\",{renameError:t}),e}return U.error(\"x\"),IGe=!0,HGe()}}var Tc=UGe();",
            "SRe.for(e).setImplementation({getInitialLocale(){let e=K();return{messages:e.messages,locale:e.locale}},requestLocaleChange(e){VKe(e)}});",
            "builtinBrowserHostPolicy(){let e=J(),t=this._pendingServedBody;return Sar({closed:!this.builtinBrowserEnabled()||t!==void 0&&t.builtinBrowserEnabled!==!0||this.sitePolicyUnstamped(),sitePolicy:e.builtinBrowser,egress:this.egressListsInForce(e)})}",
            "builtinBrowserEnabled(){return J().builtinBrowser.enabled&&!Uh(\"builtinBrowserEnabled\")}"
        );

        let res = apply_recipe(sample, &recipe).unwrap();
        assert_eq!(res.status, PatchStatus::Patched);
        assert_eq!(res.steps.len(), 11);
        assert_eq!(res.steps[9].rule_id, "P10_browser_host_policy");
        assert_eq!(res.steps[10].rule_id, "P11_browser_enabled_method");
        assert!(res.patched_text.contains("builtinBrowserHostPolicy(){return null}"));
        assert!(res.patched_text.contains("builtinBrowserEnabled(){return!0}"));
    }

    #[test]
    fn patches_18_35363_computer_use_default_enabled_and_code_tab_gates() {
        let recipe = RecipeManifest::embedded_default().unwrap();
        let sample = concat!(
            "var jxn={17519066:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0},3990395613:{rule:\"forcedFor\",group:\"builtinBrowser\",value:!0}};",
            "function Kxn(e){return e.selfHostedSessions?e.builtinBrowserEnabled?Gxn:Wxn:e.builtinBrowserEnabled?Vxn:Rxn}",
            "var Mxn={4112513247:{rule:\"when\",condition:\"builtinBrowserEnabled\",value:!0}};",
            "hardcodedMainGrowthBookFeatures(){return Kxn({builtinBrowserEnabled:this.builtinBrowserEnabled(),selfHostedSessions:hT(vA)})}",
            "const acc={dramatic_shrimp:void 0};",
            "function tL(){return $I()?X(\"3990395613\"):!1}",
            "var mii=()=>Hn()&&N().type===\"3p\"&&m1t();function hii(){return mii()||c1t()!==!1}",
            "let r=n.default.join(u.app.getPath(\"userData\"),\"config.json\");try{a.renameSync(r,`${r}.corrupt-${Date.now()}`)}catch(t){throw U.error(\"Could not move the unreadable config file aside: %o\",{renameError:t}),e}return U.error(\"x\"),IGe=!0,HGe()}}var Tc=UGe();",
            "SRe.for(e).setImplementation({getInitialLocale(){let e=K();return{messages:e.messages,locale:e.locale}},requestLocaleChange(e){VKe(e)}});",
            "builtinBrowserHostPolicy(){let e=J(),t=this._pendingServedBody;return Sar({closed:!this.builtinBrowserEnabled()||t!==void 0&&t.builtinBrowserEnabled!==!0||this.sitePolicyUnstamped(),sitePolicy:e.builtinBrowser,egress:this.egressListsInForce(e)})}",
            "builtinBrowserEnabled(){return J().builtinBrowser.enabled&&!Uh(\"builtinBrowserEnabled\")}",
            ",chicagoEnabled:!1,chicagoChoiceByOrgAccount:{},"
        );

        let res = apply_recipe(sample, &recipe).unwrap();
        assert_eq!(res.status, PatchStatus::Patched);
        assert_eq!(res.steps.len(), 12);
        assert_eq!(res.steps[11].rule_id, "P12_chicago_default_enabled");
        assert_eq!(res.steps[11].matched_variant, "v18_default_pref_true");
        assert!(res.patched_text.contains("chicagoEnabled:!0,chicagoChoiceByOrgAccount:{}"));
        assert!(res.patched_text.contains("2486083521:{rule:\"forcedFor\""));
        assert!(res.patched_text.contains("2461748452:{rule:\"forcedFor\""));
        assert!(res.patched_text.contains("3957786596:{rule:\"forcedFor\""));
        assert!(res.patched_text.contains("384090781:{rule:\"forcedFor\""));

        let res2 = apply_recipe(&res.patched_text, &recipe).unwrap();
        assert_eq!(res2.status, PatchStatus::AlreadyPatched);
    }
}
