"""Synchronous MCP stdio client shared by the integration tests."""
import json
import queue
import subprocess
import threading
import time


class McpClient:
    def __init__(self, argv, timeout=30, *, stderr=None, observe_response=None):
        self.argv = argv
        self.timeout = timeout
        self.stderr = stderr
        self.observe_response = observe_response
        self.last_response_bytes = 0
        self.sequence = 0
        self.messages = queue.Queue()

    def __enter__(self):
        self.process = subprocess.Popen(
            self.argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.stderr,
            text=True, encoding="utf-8", bufsize=1,
        )
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()
        try:
            version = "2025-11-25"
            self.initialized = self.request("initialize", {
                "protocolVersion": version,
                "capabilities": {},
                "clientInfo": {"name": "compression-tool-integration", "version": "1"},
            })
            assert self.initialized["protocolVersion"] == version, self.initialized
            self.notify("notifications/initialized")
        except BaseException:
            self._close(force=True)
            raise
        return self

    def _read(self):
        try:
            for line in self.process.stdout.buffer:
                self.messages.put(line)
        finally:
            self.messages.put(None)

    def _send(self, message):
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        self.process.stdin.flush()

    def notify(self, method, params=None):
        message = {"method": method}
        if params is not None:
            message["params"] = params
        self._send(message)

    def request(self, method, params=None):
        self.sequence += 1
        message = {"id": self.sequence, "method": method}
        if params is not None:
            message["params"] = params
        self._send(message)
        until = time.monotonic() + self.timeout
        while True:
            try:
                line = self.messages.get(timeout=max(0, until - time.monotonic()))
            except queue.Empty as err:
                raise TimeoutError(f"No response to {method} within {self.timeout}s") from err
            if line is None:
                raise RuntimeError(f"MCP stdout closed while waiting for {method}")
            response = json.loads(line)
            assert response.get("jsonrpc") == "2.0", response
            if "id" not in response and "method" in response:
                continue  # Server notifications have no response.
            assert response.get("id") == self.sequence, response
            self.last_response_bytes = len(line)
            if self.observe_response is not None:
                self.observe_response(method, params, self.last_response_bytes, response)
            if "error" in response:
                raise RuntimeError(response["error"])
            return response["result"]

    def tools(self):
        return self.request("tools/list")["tools"]

    def call(self, name, arguments):
        reply = self.request("tools/call", {"name": name, "arguments": arguments})
        if reply.get("isError"):
            raise RuntimeError(" ".join(v["text"] for v in reply["content"] if v["type"] == "text"))
        return reply["structuredContent"]

    def _close(self, force):
        try:
            if force and self.process.poll() is None:
                self.process.kill()
            self.process.stdin.close()
            try:
                result = self.process.wait(timeout=self.timeout)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
                raise
            if not force and result:
                raise RuntimeError(f"MCP server exited with status {result}")
        finally:
            self.reader.join(timeout=self.timeout)
            self.process.stdout.close()

    def __exit__(self, exc_type, exc, traceback):
        self._close(force=exc_type is not None)
