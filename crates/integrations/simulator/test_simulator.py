import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from app_server import Simulator

HERE = Path(__file__).resolve().parent


class SimulatorTests(unittest.TestCase):
    def start(self, **scenario):
        self.model = Simulator(scenario)
        self.rid = 0
        self.assertIn("error", self.rpc("account/read")[0])
        self.assertIn("result", self.rpc("initialize")[0])
        self.assertEqual(self.model.receive({"method": "initialized"}), [])

    def rpc(self, method, **params):
        self.rid += 1
        return self.model.receive({"id": self.rid, "method": method, "params": params})

    def test_interleaved_conversations_and_virtual_clock(self):
        self.start(threads=[{"id": "a", "updatedAt": 5},
                            {"id": "b", "updatedAt": 2, "status": {"type": "notLoaded"}}],
                   completeAfterMs=250)
        first = self.rpc("thread/list", limit=1)[0]["result"]
        self.assertEqual(first["data"][0]["id"], "a")
        second = self.rpc("thread/list", cursor=first["nextCursor"])[0]["result"]
        self.assertEqual(second["data"][0]["id"], "b")
        self.rpc("thread/resume", threadId="b")
        fields = {"threadId": "b", "input": [{"type": "text", "text": "Try blue."}]}
        events = self.rpc("turn/start", **fields)
        self.assertEqual(events[0]["params"]["status"]["type"], "active")
        self.assertEqual(events[1]["result"]["turn"]["status"], "inProgress")
        self.assertEqual(events[2]["method"], "turn/started")
        self.assertIn("error", self.rpc("turn/start", **fields)[0])
        self.assertEqual(self.rpc("thread/list")[0]["result"]["data"][0]["id"], "b")
        self.assertEqual(self.model.advance(100), [])
        self.rpc("turn/start", threadId="a", input=fields["input"])
        self.assertEqual(self.model.advance(149), [])
        self.assertEqual(self.model.next_ms, 1)
        completed = self.model.advance(1)
        self.assertEqual(completed[0]["method"], "turn/completed")
        self.assertEqual(completed[0]["params"]["threadId"], "b")
        self.assertEqual(completed[1]["params"]["status"]["type"], "idle")
        self.assertEqual(events[1]["result"]["turn"]["status"], "inProgress")
        self.assertEqual(self.model.advance(100)[0]["params"]["threadId"], "a")
        self.rpc("turn/start", **fields)
        turns = self.rpc("thread/turns/list", threadId="b")[0]["result"]["data"]
        self.assertEqual([t["status"] for t in turns], ["inProgress", "completed"])
        self.assertEqual(turns[1]["items"][0]["content"], fields["input"])

    def test_fault_sequence_and_out_of_order_replies(self):
        self.start(account=None, faults={"thread/read": [
            {"delayMs": 20}, {"wrongId": True}, {"blocked": True}, {"offline": True}
        ]})
        self.assertIsNone(self.rpc("account/read")[0]["result"]["account"])
        self.assertEqual(self.rpc("thread/read", threadId="a"), [])
        delayed = self.rid
        wrong = self.rpc("thread/read", threadId="a")[0]
        self.assertNotEqual(wrong["result"]["thread"]["id"], "a")
        self.assertIn("error", self.rpc("thread/read", threadId="a")[0])
        self.assertEqual(self.model.advance(20)[0]["id"], delayed)
        self.assertEqual(self.rpc("thread/read", threadId="a"), [])
        self.assertTrue(self.model.closed)

    def test_cli_trace_and_proxy_refusal(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp, "trace.jsonl")
            env = {"HOOP_SIM_SCENARIO": str(HERE / "scenarios/review.json"),
                   "HOOP_SIM_LOG": str(path)}
            cli = [sys.executable, "-B", str(HERE / "codex"), "app-server"]
            proxy = subprocess.run(cli + ["proxy"], env=env, timeout=5)
            self.assertNotEqual(proxy.returncode, 0)
            messages = [{"id": 1, "method": "initialize"}, {"method": "initialized"},
                        {"id": 2, "method": "thread/list"}]
            response = subprocess.run(cli + ["--stdio"], env=env, timeout=5, check=True,
                                      text=True, capture_output=True,
                                      input="".join(json.dumps(m) + "\n" for m in messages))
            trace = list(map(json.loads, path.read_text().splitlines()))
            self.assertEqual([r["message"] for r in trace if r["direction"] == "in"], messages)
            self.assertEqual([r["message"] for r in trace if r["direction"] == "out"],
                             list(map(json.loads, response.stdout.splitlines())))
            self.assertEqual(trace[-1]["message"]["result"]["data"][0]["id"], "design-1")


if __name__ == "__main__":
    unittest.main()
