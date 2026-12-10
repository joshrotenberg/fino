"""Compare the Fino workflow with direct Due MCP calls using live workers."""

import argparse
import asyncio
from contextlib import suppress
import json
import os
from pathlib import Path
import signal
import tempfile
from time import monotonic


WORKFLOW = Path(__file__).with_name("workflow.luau").resolve()
PROVIDERS = ("claude", "codex")
FIRST = "Write a long numbered list of kinds of trees, one per line."
MARKER = "fino-due-follow-up"
NEXT = f"Reply with just: {MARKER}"


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


async def bounded_wait(process, operation, timeout):
    try:
        return await asyncio.wait_for(operation, timeout)
    except TimeoutError:
        with suppress(ProcessLookupError):
            os.killpg(process.pid, signal.SIGKILL)
        await process.wait()
        raise


def live_text(item, run, provider):
    if item.get("run") != run or item["kind"] != "native":
        return False
    data = item["data"]
    if data.get("provider") != provider:
        return False
    if provider == "codex":
        return data.get("method") == "item/agentMessage/delta" and bool(data["params"].get("delta"))
    native = data["event"]
    if native["type"] != "stream_event" or native.get("parent_tool_use_id") is not None:
        return False
    event = native["event"]
    return (
        event["type"] == "content_block_delta"
        and event["delta"]["type"] == "text_delta"
        and bool(event["delta"]["text"])
    )


async def raw_lifecycle(due, root, provider):
    process = await asyncio.create_subprocess_exec(
        due, "mcp", "--cwd", root, stdin=asyncio.subprocess.PIPE,
        stdout=asyncio.subprocess.PIPE, limit=8 * 1024 * 1024, start_new_session=True,
    )
    request_id = 0

    async def request(method, params, *, notification=False):
        nonlocal request_id
        message = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notification:
            request_id += 1
            message["id"] = request_id
        process.stdin.write((json.dumps(message) + "\n").encode())
        await process.stdin.drain()
        if notification:
            return None
        async with asyncio.timeout(12):
            while True:
                line = await process.stdout.readline()
                check(line, f"Due disconnected during {method}")
                response = json.loads(line)
                check(not ("method" in response and "id" in response), "unexpected request from Due")
                if response.get("id") == request_id:
                    check("result" in response, f"{method}: {response.get('error')}")
                    return response["result"]

    async def tool(name, **arguments):
        reply = await request("tools/call", {"name": name, "arguments": arguments})
        body = reply.get("structuredContent")
        check(body is not None and not reply.get("isError"), f"Due {name} failed: {body}")
        return body

    async def drain_finished(session, run, cursor):
        terminal = False
        while True:
            page = await tool("read_items", session=session, after=cursor)
            terminal = terminal or any(item.get("run") == run and item["kind"] == "run_finished" for item in page["items"])
            if page["cursor"] == page["latest_cursor"]:
                check(terminal, "Due journal has no terminal event for its finished run")
                return page["cursor"]
            check(page["cursor"] > cursor, "Due journal cursor failed to advance")
            cursor = page["cursor"]

    async def close():
        process.stdin.close()
        await bounded_wait(process, process.wait(), 15)
        check(process.returncode == 0, f"Due server exited {process.returncode}")

    try:
        async with asyncio.timeout(45):
            await request("initialize", {
                "protocolVersion": "2025-03-26", "capabilities": {},
                "clientInfo": {"name": "fino-due-parity", "version": "1"},
            })
            await request("notifications/initialized", {}, notification=True)
            rows = await tool("session_list", here=True, n=3, prompt_chars=1)
            check(rows["outcome"] == "ok", "Due discovery failed")
            first = await tool("spawn", provider=provider, access="read", prompt=FIRST, timeout_ms=20000)
            session, run = first["session"], first["run"]
            check(first["provider"] == provider and first["access"] == "read", "Due changed worker settings")

            cursor = 0
            while True:
                state = await tool("inspect", run=run)
                check(state["state"] != "finished", "Due finished before live text was observed")
                page = await tool("read_items", session=session, after=cursor)
                cursor = page["cursor"]
                if any(live_text(item, run, provider) for item in page["items"]):
                    break
                await asyncio.sleep(0.025)

            first = await tool("interrupt", run=run)
            check(first["session"] == session and first["run"] == run and first["state"] == "finished",
                  "Due interrupted a different run or did not settle")
            first_result = first["result"]
            check(first_result["status"] == "cancelled", "Due run settled before cancellation")
            cursor = await drain_finished(session, run, cursor)

            follow = await tool("follow_up", session=session, prompt=NEXT, timeout_ms=20000)
            check(follow["session"] == session and follow["run"] != run and follow["access"] == "read",
                  "Due changed the session, reused the run, or changed access")
            stale = await tool("interrupt", run=run)
            check(stale["run"] == run and stale["result"]["status"] == "cancelled", "stale interrupt changed the old result")
            while follow["state"] != "finished":
                await asyncio.sleep(0.025)
                follow = await tool("inspect", run=follow["run"])
            follow_result = follow["result"]
            check(follow_result["status"] == "succeeded" and follow_result["text"].strip() == MARKER,
                  f"Due follow-up returned {follow_result['status']}: {follow_result['text']}")
            check(first_result["session_id"] and follow_result["session_id"] == first_result["session_id"],
                  "Due changed the native conversation")
            await drain_finished(session, follow["run"], cursor)
            release = await tool("release_session", session=session)
            check(release.get("released") and not release.get("exit_error"), "Due worker release failed")
            report = len(rows["sessions"]), first_result["status"], follow_result["text"].strip()
    except BaseException as error:
        try:
            await close()
        except Exception as cleanup:
            error.add_note(f"Due shutdown also failed: {cleanup}")
        raise
    await close()
    return report


async def fino_lifecycle(fino, due, root, provider):
    process = await asyncio.create_subprocess_exec(
        fino, "--mcp", WORKFLOW, due, root, provider,
        stdout=asyncio.subprocess.PIPE, start_new_session=True,
    )
    try:
        stdout, _ = await bounded_wait(process, process.communicate(), 60)
    except asyncio.CancelledError as error:
        with suppress(ProcessLookupError):
            os.killpg(process.pid, signal.SIGINT)
        try:
            await bounded_wait(process, process.communicate(), 15)
        except Exception as cleanup:
            error.add_note(f"Fino shutdown also failed: {cleanup}")
        raise
    lines = stdout.decode().splitlines()
    check(process.returncode == 0 and len(lines) >= 4, f"Fino workflow exited {process.returncode}: {lines}")
    terminal = next((index for index, line in enumerate(lines) if line.endswith(" first run")), None)
    check(terminal is not None and lines[0].startswith("discovered ")
          and any(line.startswith("live ") for line in lines[:terminal]),
          "Fino did not discover sessions and print live text before cancellation")
    check(lines[-1].startswith("released session: "), "Fino did not settle and release the session")
    status = lines[terminal].removesuffix(" first run")
    return int(lines[0].split()[1]), status, lines[-1].removeprefix("released session: ").strip()


async def verify(fino, due, providers):
    for provider in providers:
        with tempfile.TemporaryDirectory(prefix="fino-due-direct-") as raw_root:
            start = monotonic()
            raw = await raw_lifecycle(due, raw_root, provider)
            raw_time = monotonic() - start
        with tempfile.TemporaryDirectory(prefix="fino-due-luau-") as fino_root:
            start = monotonic()
            luau = await fino_lifecycle(fino, due, fino_root, provider)
            luau_time = monotonic() - start
        check(raw == luau, f"{provider} lifecycle mismatch: direct MCP {raw}, Fino {luau}")
        print(f"{provider}: {raw} (direct MCP {raw_time:.2f}s, Fino {luau_time:.2f}s)", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fino", default="fino")
    parser.add_argument("--due", default="due")
    parser.add_argument("providers", nargs="*", metavar="PROVIDER")
    args = parser.parse_args()
    providers = args.providers or PROVIDERS
    if any(provider not in PROVIDERS for provider in providers):
        parser.error("providers must be claude or codex")
    asyncio.run(verify(args.fino, args.due, providers))
