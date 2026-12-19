"""Isolated protocol fixture with no network or access to a real session."""
import sys
import json

mode = sys.argv[1]
row = {"id":"a", "name":"Design review", "status":{"type":"idle"}, "updatedAt":100}
if mode == "read-only":
    row["canAcceptDirectInput"] = False
if mode == "busy":
    row["status"]["type"] = "active"
if mode == "other":
    row["id"] = "other"

for line in sys.stdin:
    msg = json.loads(line)
    method = msg["method"]
    params = msg.get("params", {})
    if method == "initialized":
        continue
    if method == "initialize":
        result = {"userAgent":"fake"}
    elif method == "account/read":
        result = {"account":None if mode == "signed-out" else {"type":"chatgpt"}}
    elif method == "thread/list":
        result = {"data":[row]}
    elif method == "thread/read":
        assert params == {"threadId":"a","includeTurns":False}
        result = {"thread":row}
    elif method == "thread/turns/list":
        assert params["threadId"] == "a"
        result = {"data":[{"status":"inProgress" if mode == "saved-busy" else "completed"}]}
    elif method == "thread/resume":
        assert params == {"threadId":"a","excludeTurns":True}
        if mode == "wrong-resume":
            row["id"] = "b"
        if mode == "raced":
            row["status"]["type"] = "active"
        result = {"thread":row,"model":"test"}
    elif method == "turn/start":
        assert mode in ("normal","disconnected")
        assert params == {"threadId":"a","input":[{"type":"text","text":"Rows\nTwo"}]}
        if mode == "disconnected":
            sys.exit(0)
        # Interleaved notifications and server requests must not be taken as replies.
        print(json.dumps({"method":"thread/status/changed","params":{}}))
        print(json.dumps({"method":"item/commandExecution/requestApproval","id":msg["id"]}))
        assert json.loads(sys.stdin.readline())["error"]["code"] == -32601
        result = {"turn":{"id":"turn-1","status":"inProgress"}}
    else:
        raise ValueError(method)
    print(json.dumps({"id":msg["id"],"result":result}))
