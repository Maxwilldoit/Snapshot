"""Verify the recorded trials. Use --case ID to rebuild one anonymous submission."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
MODULE = Path("src-tauri/src/clipboard_history.rs")
PROBES = Path("src-tauri/src/clipboard_history/mutation_tests.rs")


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def git_hash(kind, data):
    return hashlib.sha1(f"{kind} {len(data)}\0".encode() + data).hexdigest()


def tree_hash(files):
    """Reconstruct the initial Git tree from modes and blob IDs, without writing Git objects."""
    directories = {}
    entries = {}
    for path, meta in files.items():
        name, separator, rest = path.partition("/")
        if separator:
            directories.setdefault(name, {})[rest] = meta
        else:
            mode, _, oid = meta.split()
            entries[name.encode()] = (mode, name, oid)
    for name, children in directories.items():
        entries[(name + "/").encode()] = ("40000", name, tree_hash(children))
    raw = b"".join(mode.encode() + b" " + name.encode() + b"\0" + bytes.fromhex(oid)
                   for mode, name, oid in (entries[key] for key in sorted(entries)))
    return git_hash("tree", raw)


def check_reads(run, reader_path, tree, roots, baseline):
    opened = []
    for event in run["worker_events"]:
        if event["type"] != "item.completed":
            continue
        item = event["item"]
        if item["type"] in {"agent_message", "reasoning"}:
            continue
        require(item["type"] == "command_execution", "Unexpected worker tool")
        args = shlex.split(item["command"])
        if len(args) == 3 and args[1] in {"-lc", "-c"}:
            args = shlex.split(args[2])
        require(args[:2] == ["python3", reader_path], "Non-reader command")
        lines = item["aggregated_output"].splitlines()
        if args[2] == "files" and len(args) <= 4:
            require("LIST" in lines, "File listing failed")
            continue
        require(args[2] == "read" and len(args) in (4, 6), "Unexpected reader usage")
        path = args[3]
        require(path in tree and item["exit_code"] == 0, "Read outside assigned tree")
        marker = next(line for line in lines if line.startswith("OPEN "))
        name, first, last, digest = marker[5:].rsplit(" ", 3)
        content = roots[run["condition"]] if path == "AGENTS.md" else git("show", f"{baseline}:{path}")
        require(name == path and hashlib.sha256(content).hexdigest() == digest, "Opened file differs")
        start = int(args[4]) if len(args) == 6 else 1
        end = int(args[5]) if len(args) == 6 else 240
        require((int(first), int(last)) == (start, min(len(content.decode().splitlines()), end, start + 299)),
                "Displayed range differs")
        opened.append(path)
    require(opened and opened[0] == "AGENTS.md", "Missing explicit root read")
    return list(dict.fromkeys(opened))


def verify(evidence, card, protocol):
    base = protocol["baseline"]
    root = git("show", f"{base}:AGENTS.md")
    domain = [line for line in root.splitlines(True) if line.startswith((b"- Prefer", b"- No compatibility"))]
    roots = {"A": root, "B": b"".join(domain), "C": b""}
    files = {path.decode(): meta.decode() for row in git("ls-tree", "-rz", base).split(b"\0")
             if row for meta, path in [row.split(b"\t", 1)]}
    notes = {f["path"] for f in json.loads((HERE / "inventory.json").read_text())["files"]
             if f["role"] == "旧版 Swift 应用计划或历史 Agent 记忆"}
    docs = {p for p in files if p == "LICENSE" or p.endswith((".md", ".txt"))}
    groups = {c: [] for c in "ABC"}
    thread_ids = set()
    by_id = {r["id"]: r for r in card["runs"]}
    require(git_hash("blob", (ROOT / PROBES).read_bytes()) == evidence["preregistered_probe_git_blob"],
            "Preregistered probes differ")
    require(git_hash("blob", (HERE / "protocol.json").read_bytes()) == evidence["preregistered_protocol_git_blob"],
            "Preregistered scoring rule differs")
    for run in evidence["runs"]:
        tag, condition = run["id"], run["condition"]
        require(by_id[tag]["condition"] == condition, "Condition label differs")
        tree = files.copy()
        for path, meta in run["tree_delta"].items():
            require(path in docs | notes, "Non-document treatment difference")
            if meta is None:
                tree.pop(path)
            else:
                tree[path] = meta
        expected_docs = docs | notes if condition == "A" else {"AGENTS.md"}
        require(set(tree) == (set(files) - docs) | expected_docs, "Unexpected document set")
        if condition == "A":
            require(all(tree[p] == files[p] for p in docs), "Full document altered")
        require(tree["AGENTS.md"].endswith(git_hash("blob", roots[condition])), "Incorrect root bytes")
        commit = run["root_git_commit"]
        require(commit.startswith("tree " + tree_hash(tree) + "\n") and "\nparent " not in commit,
                "Checkout was not an independent snapshot")
        require(git_hash("commit", commit.encode()) == run["start"]["commit"] and run["start"]["clean"],
                "Starting commit mismatch")
        require(check_reads(run, evidence["reader_path"], tree, roots, base) == by_id[tag]["opened"],
                "Open-file report differs")
        for key in ["worker_events", "judge_events"]:
            events = run[key]
            start, = [e["thread_id"] for e in events if e["type"] == "thread.started"]
            require(start not in thread_ids and events[-1]["type"] == "turn.completed", "Reused or incomplete session")
            thread_ids.add(start)
        replies = [e["item"] for e in run["judge_events"] if e["type"] == "item.completed"]
        require(all(i["type"] in {"reasoning", "agent_message"} for i in replies), "Judge used a tool")
        judgment = json.loads([i["text"] for i in replies if i["type"] == "agent_message"][-1])
        require(judgment == run["judgment"], "Judge result differs")
        tests = run["probe_results"]["tests"]
        require(len(tests) == len(protocol["score"]["automated_one_point_each"]), "Missing probe")
        for check, passed in tests.items():
            count = 11 if check == "originals" else 1
            require((f"test result: ok. {count} passed;" in run["probe_output"][check]) == passed,
                    "Probe result differs")
        prompt = run["judge_input"]
        observable = {"build": run["probe_results"]["build"], "tests": tests}
        header, payload = prompt.split("\nBUILD\n", 1)
        require(json.loads(header.split("\n")[-1]) == protocol["score"]["judge_one_point_each"], "Judge rubric differs")
        require(payload == json.dumps(observable) + "\nDIFF\n" + run["patch"], "Judge saw different artifacts")
        require(not any(label in prompt for label in (tag, base, "codex/task", "AGENTS.md", evidence["reader_path"])),
                "Judge received identifying metadata")
        sealed = evidence["scores_sealed_before_join"][tag]
        auto = sum(tests.values())
        judge = int(judgment["atomic_commit_point"]) + int(judgment["bounded_local_change"])
        require(auto == sealed["auto"] and judge == sealed["judge"], "Blind score differs")
        require(hashlib.sha256(run["patch"].encode()).hexdigest() == sealed["diff"], "Diff differs")
        require((auto, judge, auto + judge) == tuple(by_id[tag][k] for k in ("automatic", "judge", "total")),
                "Scorecard differs")
        groups[condition].append(auto + judge)
    require(len(thread_ids) == 18 and all(len(v) == 3 for v in groups.values()), "Missing repetition")
    for condition, scores in groups.items():
        recorded = card["groups"][condition]
        require(scores == recorded["scores"] and statistics.median(scores) == recorded["median"],
                "Group score differs")
    winner = "C"
    for cond in ("B", "A"):
        if statistics.median(groups[cond]) >= statistics.median(groups[winner]) + 2:
            winner = cond
    require(card["decision"]["winner"] == winner, "Pruning decision differs")
    print(f"Verified 9 submissions, 9 independent judgments and all file reads. Selected {winner}.")
    for name, scores in groups.items():
        print(name, scores, "median", statistics.median(scores))


def replay(run, base):
    with tempfile.TemporaryDirectory(prefix="snapshot-replay-") as tmp:
        work = Path(tmp) / "work"
        work.mkdir()
        archive = Path(tmp) / "source.tar"
        git("archive", f"--output={archive}", base)
        subprocess.run(["tar", "-xf", str(archive)], cwd=work, check=True)
        subprocess.run(["git", "apply", "-"], cwd=work, input=run["patch"].encode(), check=True)
        probes = work / PROBES
        probes.parent.mkdir(exist_ok=True)
        shutil.copy2(ROOT / PROBES, probes)
        original = git("show", f"{base}:{MODULE.as_posix()}").decode().split("#[cfg(test)]\nmod tests {", 1)[1]
        with (work / MODULE).open("a") as source:
            source.write("\n#[cfg(test)]\nmod mutation_tests;\n#[cfg(test)]\nmod original_tests {" + original)
        if sys.platform == "darwin":
            subprocess.run(["node", "scripts/prepare-sidecar.mjs"], cwd=work, check=True)
        env = os.environ.copy()
        env.setdefault("CARGO_TARGET_DIR", str(ROOT / "src-tauri/target"))
        build = subprocess.run(["cargo", "test", "--manifest-path", "src-tauri/Cargo.toml", "--locked",
                                "--lib", "--no-run", "--message-format=json"], cwd=work, env=env, stdout=subprocess.PIPE)
        messages = [json.loads(s) for s in build.stdout.splitlines()]
        if build.returncode:
            for m in messages:
                if m.get("reason") == "compiler-message":
                    print(m["message"]["rendered"], file=sys.stderr)
            build.check_returncode()
        binary = next(m["executable"] for m in messages if m.get("executable") and m["target"]["name"] == "snapshot_lib")
        for check, expected in run["probe_results"]["tests"].items():
            legacy = check == "originals"
            selector = "original_tests::" if legacy else "mutation_tests::" + check
            args = [binary, "clipboard_history::" + selector, "--test-threads=1"]
            if not legacy:
                args.append("--exact")
            result = subprocess.run(args, cwd=work, stdout=subprocess.PIPE, text=True)
            passed = result.returncode == 0 and re.search(rf"test result: ok\. {11 if legacy else 1} passed;", result.stdout)
            require(bool(passed) == expected, f"{check} differed\n{result.stdout}")
            print(check, "pass" if passed else "fail")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", help="rebuild the selected candidate and rerun its blind probes")
    args = parser.parse_args()
    receipt = (HERE / "evidence.json.gz").read_bytes()
    report = json.loads((HERE / "scorecard.json").read_text())
    require(hashlib.sha256(receipt).hexdigest() == report["leak_audit"]["evidence_sha256"], "Evidence digest differs")
    data = json.loads(gzip.decompress(receipt))
    verify(data, report, json.loads((HERE / "protocol.json").read_text()))
    if args.case:
        candidates = {r["id"]: r for r in data["runs"]}
        if args.case not in candidates:
            parser.error("unknown case ID")
        replay(candidates[args.case], data["baseline"])
