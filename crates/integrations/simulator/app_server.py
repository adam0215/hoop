"""Small event-driven Codex App Server simulator. No processes, accounts or I/O."""
from copy import deepcopy
from heapq import heappop, heappush
from itertools import count


class Simulator:
    """Pass JSON-compatible messages to receive(). Advance the clock explicitly.

    The caller owns transport and time. Both methods return a list of outbound
    messages in protocol order. No real sleeps or threads in the model.
    """

    def __init__(self, scenario=None):
        config = deepcopy(scenario or {})
        self.account = config.get("account", {"type": "chatgpt"})
        self.duration = config.get("completeAfterMs", 1000)
        self.faults = config.get("faults", {})
        self.threads = {}
        self.now = 0
        self.closed = False
        self._phase = "new"
        self._events = []
        self._order = count()
        self._turns = count(1)
        self._pending = {}
        self._queue = {}
        self._out = []
        for row in config.get("threads", [{"id": "a", "name": "Design review"}]):
            key = row["id"]
            if not key or key in self.threads:
                raise ValueError("Expected distinct nonempty thread IDs")
            self.threads[key] = {
                "updatedAt": 100, "preview": "", "status": {"type": "idle"},
                "turns": [], **row,
            }
        self._updated = max((r["updatedAt"] for r in self.threads.values()), default=0)

    @property
    def next_ms(self):
        return max(0, self._events[0][0] - self.now) if self._events else None

    def _after(self, delay, callback):
        if not isinstance(delay, int) or delay < 0:
            raise ValueError("Expected a nonnegative millisecond delay")
        heappush(self._events, (self.now + delay, next(self._order), callback))

    def advance(self, milliseconds):
        if milliseconds < 0:
            raise ValueError("Cannot reverse time")
        target = self.now + milliseconds
        while self._events and self._events[0][0] <= target and not self.closed:
            self.now, _, callback = heappop(self._events)
            callback()
        self.now = target
        result, self._out = self._out, []
        return result

    def receive(self, message):
        if self.closed:
            raise EOFError("Simulator disconnected")
        message = deepcopy(message)
        if "method" not in message:
            pending = self._pending.pop(message.get("id"), None)
            if pending:
                if message.get("error", {}).get("code") == -32601:
                    pending()
                else:
                    self._error(message["id"], "Expected an unsupported approval response")
        else:
            fault = self.faults.get(message["method"], {})
            if isinstance(fault, list):
                fault = fault.pop(0) if fault else {}
            self._after(fault.get("delayMs", 0), lambda: self._handle(message, fault))
        return self.advance(0)

    def _emit(self, **packet):
        self._out.append(deepcopy(packet))

    def _error(self, rid, message, code=-32602):
        self._emit(id=rid, error={"code": code, "message": message})

    @staticmethod
    def _view(row, turns=False):
        return {**row, "turns": row["turns"] if turns else []}

    @staticmethod
    def _page(rows, params):
        start = int(params.get("cursor") or 0)
        end = start + max(1, params.get("limit") or 100)
        return {"data": rows[start:end], "nextCursor": str(end) if end < len(rows) else None}

    def _handle(self, message, fault):
        rid = message.get("id")
        method = message["method"]
        params = message.get("params") or {}
        if fault.get("offline"):
            self.closed = True
            return
        if fault.get("blocked"):
            return self._error(rid, "Request blocked")
        if method == "initialize" and self._phase == "new":
            self._experimental = params.get("capabilities", {}).get("experimentalApi")
            self._phase = "starting"
            return self._emit(id=rid, result={"userAgent": "hoop-simulator/1"})
        if method == "initialized" and self._phase == "starting":
            self._phase = "ready"
            return
        if self._phase != "ready":
            return self._error(rid, "Not initialized", -32002)
        if method == "account/read":
            return self._emit(id=rid, result={"account": self.account, "requiresOpenaiAuth": True})
        if method == "thread/list":
            rows = [self._view(t) for t in self.threads.values()
                    if bool(t.get("archived")) == bool(params.get("archived"))]
            rows.sort(key=lambda t: t["updatedAt"], reverse=params.get("sortDirection") != "asc")
            return self._emit(id=rid, result=self._page(rows, params))
        if method not in ("thread/read", "thread/resume", "thread/turns/list", "turn/start",
                          "thread/queue/add", "thread/queue/list"):
            return self._error(rid, "Method not found", -32601)
        row = self.threads.get(params.get("threadId"))
        if row is None:
            return self._error(rid, "Thread not found")
        if fault.get("writer"):
            key = "other" if fault.get("wrongId") else row["id"]
            return self._error(rid, f"thread {key} already has an active writer", -32600)
        if method.startswith("thread/queue/"):
            if not self._experimental:
                return self._error(rid, "Experimental API required")
            queue = self._queue.setdefault(row["id"], [])
            if method == "thread/queue/list":
                return self._emit(id=rid, result=self._page(queue, params))
            message_id = params.get("clientUserMessageId")
            if not message_id or not params.get("input") or not self.account:
                return self._error(rid, "Invalid submission")
            submission = {"id": f"queued-{len(queue) + 1}", "input": params["input"],
                          "clientUserMessageId": "other" if fault.get("wrongId") else message_id}
            queue.append(submission)
            return self._emit(id=rid, result={"queuedSubmission": submission})
        if fault.get("race"):
            row["status"] = {"type": "active", "activeFlags": []}
        if method == "thread/turns/list":
            turns = row["turns"][:]
            if params.get("sortDirection") != "asc":
                turns.reverse()
            if params.get("itemsView") == "notLoaded":
                turns = [{**t, "items": []} for t in turns]
            return self._emit(id=rid, result=self._page(turns, params))
        if method == "turn/start":
            return self._start(rid, row, params, fault)
        resume = method == "thread/resume"
        if resume and row["status"]["type"] == "notLoaded":
            row["status"] = {"type": "idle"}
        view = self._view(row, not params.get("excludeTurns") if resume else params.get("includeTurns"))
        if fault.get("wrongId"):
            view["id"] = "wrong-" + row["id"]
        result = {"thread": view}
        if resume:
            result["model"] = "simulated"
        self._emit(id=rid, result=result)

    def _start(self, rid, row, params, fault):
        if not self.account or row.get("canAcceptDirectInput") is False:
            return self._error(rid, "Direct input blocked")
        if row["status"]["type"] != "idle":
            return self._error(rid, "Thread already active")
        content = params.get("input")
        if not isinstance(content, list) or not content or not all(
            isinstance(item, dict) and item.get("type") == "text"
            and isinstance(item.get("text"), str) and item["text"].strip() for item in content
        ):
            return self._error(rid, "Expected text input")
        if fault.get("approval"):
            # Exercise ID collisions between server requests and client requests.
            self._pending[rid] = lambda: self._start(rid, row, params, {})
            return self._emit(id=rid, method="item/commandExecution/requestApproval",
                              params={"threadId": row["id"], "itemId": "simulated"})
        used = {t["id"] for r in self.threads.values() for t in r["turns"]}
        key = f"turn-{next(self._turns)}"
        while key in used:
            key = f"turn-{next(self._turns)}"
        turn = {"id": key, "status": "inProgress", "items": [
            {"id": key + "-input", "type": "userMessage", "content": content}
        ]}
        row["turns"].append(turn)
        self._updated += 1
        row["updatedAt"] = self._updated
        self._status(row, {"type": "active", "activeFlags": []})
        self._emit(id=rid, result={"turn": turn})
        self._emit(method="turn/started", params={"threadId": row["id"], "turn": turn})

        def complete():
            turn["status"] = "completed"
            self._emit(method="turn/completed", params={"threadId": row["id"], "turn": turn})
            self._status(row, {"type": "idle"})

        if self.duration is not None:
            self._after(self.duration, complete)

    def _status(self, row, status):
        row["status"] = status
        self._emit(method="thread/status/changed", params={"threadId": row["id"], "status": status})
