// ExecuteScript returns synchronously. Keep just the selected fields for the
// next poll in this document. No host objects or posting messages to Windows.
(() => {
    if (location.origin !== "https://cursor.com" || window !== window.top ||
        !(location.pathname === "/robots.txt" || /^\/dashboard(?:\/|$)/.test(location.pathname))) return null;
    const key = Symbol.for("smooth.cursor.usage");
    const numeric = value => typeof value === "number" && Number.isFinite(value)
        || typeof value === "string" && /^\d{1,16}(\.\d{1,10})?$/.test(value);
    const decimal = value => numeric(value) && value >= 0 && value <= 1e12 ? value : undefined;
    const percent = value => numeric(value) && value >= 0 && value <= 100 ? value : undefined;
    const flag = value => typeof value === "boolean" ? value : undefined;
    const time = value => numeric(value) && value >= 0 && value < 1e16 ||
        typeof value === "string" && /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,9})?(?:Z|[+-]\d\d:\d\d)$/.test(value)
        ? value : undefined;
    function cursor(data) {
        const plan = data?.individualUsage?.plan;
        return {
            individualUsage: {plan: {
                totalPercentUsed: percent(plan?.totalPercentUsed),
                autoPercentUsed: percent(plan?.autoPercentUsed),
                apiPercentUsed: percent(plan?.apiPercentUsed),
                used: decimal(plan?.used), limit: decimal(plan?.limit),
            }},
            billingCycleStart: time(data?.billingCycleStart),
            billingCycleEnd: time(data?.billingCycleEnd),
            isUnified: flag(data?.isUnified),
        };
    }
    function grok(data) {
        return {
            usagePercent: percent(data?.usagePercent),
            nextResetTimestampUtc: time(data?.nextResetTimestampUtc),
            currentPeriodStart: time(data?.currentPeriodStart),
            hasNonZeroIncludedLimit: flag(data?.hasNonZeroIncludedLimit),
            includedLimitZero: flag(data?.includedLimitZero),
            usesPooledEnterpriseAllowance: flag(data?.usesPooledEnterpriseAllowance),
            sandTrialExpiresAt: time(data?.sandTrialExpiresAt),
            isUnified: flag(data?.isUnified),
        };
    }
    if (Object.hasOwn(window, key)) {
        const result = window[key];
        return result ? [cursor(result[0]), grok(result[1])] : null;
    }
    Object.defineProperty(window, key, {value: null, writable: true});
    async function read(endpoint, filter, options) {
        try {
            const response = await fetch("https://cursor.com" + endpoint, {
                ...options, mode: "same-origin", credentials: "include", redirect: "error",
                cache: "no-store", signal: AbortSignal.timeout(9000),
            });
            if (response.ok) return filter(await response.json());
        } catch (_) {}
        return {};
    }
    Promise.all([
        read("/api/usage-summary", cursor, {method: "GET"}),
        read("/api/dashboard/get-sand-usage-status", grok, {
            method: "POST", headers: {"Content-Type": "application/json"}, body: "{}",
        }),
    ]).then(values => {window[key] = values;});
    return null;
})()
