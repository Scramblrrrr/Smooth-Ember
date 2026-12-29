// Run with node --test. Only fixture responses enter this isolated page.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const { runInNewContext } = require("node:vm");

const script = readFileSync(join(__dirname, "usage.js"), "utf8");
const origin = "https://cursor.com";

function page(pathname, fixtures) {
    const requests = [];
    const context = {
        window: {},
        location: { origin, pathname },
        AbortSignal,
        fetch: async (url, options) => {
            requests.push([url, options]);
            const body = fixtures[requests.length - 1];
            return { ok: !!body, json: async () => body };
        },
    };
    context.window.top = context.window;
    const poll = () => JSON.parse(JSON.stringify(runInNewContext(script, context)));
    return { context, requests, poll };
}

test("unrelated origins, routes and frames cannot initiate usage reads", () => {
    const p = page("/login", []);
    assert.equal(p.poll(), null);
    p.context.location = { origin: origin + ".example", pathname: "/dashboard" };
    assert.equal(p.poll(), null);
    p.context.location.origin = origin;
    p.context.window.top = {};
    assert.equal(p.poll(), null);
    assert.equal(p.requests.length, 0);
});

test("the two zeroes and fractional weekly usage survive filtering with no account details", async () => {
    const c = { individualUsage: { plan: { autoPercentUsed: 0, apiPercentUsed: 0 } }, billingCycleEnd: "2027-01-23T12:00:00Z" };
    const g = { usagePercent: 0.248, nextResetTimestampUtc: "2026-12-29T13:54:33.179Z", isUnified: false };
    const p = page("/dashboard/spending", [{ ...c, account: "ignore" }, { ...g, extra: "ignore" }]);
    assert.equal(p.poll(), null);
    await new Promise(setImmediate);
    assert.deepEqual(p.poll(), [c, g]);
    assert.deepEqual(p.poll(), [c, g]);
    assert.deepEqual(p.requests.map(([url, opts]) => [url, opts.method]), [
        [origin + "/api/usage-summary", "GET"],
        [origin + "/api/dashboard/get-sand-usage-status", "POST"],
    ]);
    for (const [, opts] of p.requests) {
        assert.equal(opts.mode, "same-origin");
        assert.equal(opts.redirect, "error");
    }
});

test("a missing Grok allowance leaves the Cursor response intact", async () => {
    const p = page("/robots.txt", [{ individualUsage: { plan: { used: 11, limit: 80, apiPercentUsed: -1 } } }, null]);
    assert.equal(p.poll(), null);
    await new Promise(setImmediate);
    assert.deepEqual(p.poll(), [{ individualUsage: { plan: { used: 11, limit: 80 } } }, {}]);
});
