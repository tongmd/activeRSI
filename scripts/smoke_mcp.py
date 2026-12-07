"""Offline lifecycle smoke: actual MCP stdio and HTTP, no model/network provider calls."""
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def run(binary):
    with ExitStack() as stack:
        root = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        cli = [binary, '--workspace', str(root)]
        daemon = subprocess.Popen([*cli, 'serve-workspace'], stdout=subprocess.DEVNULL)
        stack.callback(daemon.wait, 5)
        stack.callback(daemon.terminate)
        address = Path(f'/tmp/activersi-{os.geteuid()}/{digest(str(root))[:32]}.sock')
        for _ in range(200):
            if address.exists():
                stack.callback(address.unlink, missing_ok=True)
                break
            assert daemon.poll() is None, 'workspace service stopped'
            time.sleep(0.025)
        else:
            raise AssertionError('workspace service did not start')

        def cmd(*args):
            return json.loads(subprocess.check_output([*cli, *args], timeout=8))

        assert cmd('init')['status'] == 'initialized'
        server = subprocess.Popen([*cli, 'mcp'], stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, text=True)
        stack.callback(server.wait, 5)
        stack.callback(server.terminate)
        count = 0

        def rpc(method, params=None, notification=False):
            nonlocal count
            count += 1
            message = {'jsonrpc': '2.0', 'method': method, 'params': params or {}}
            if not notification:
                message['id'] = count
            server.stdin.write(json.dumps(message) + '\n')
            server.stdin.flush()
            if notification:
                return None
            import select
            assert select.select([server.stdout], [], [], 10)[0], f'{method} timed out'
            result = json.loads(server.stdout.readline())
            assert result['id'] == count and 'error' not in result, result
            return result['result']

        def tool(name, args=None):
            result = rpc('tools/call', {'name': 'activersi_' + name, 'arguments': args or {}})
            assert not result['isError'], result
            return result['structuredContent']

        assert rpc('initialize', {'protocolVersion': '2025-06-18'})['serverInfo']['version'] == '0.3.0'
        rpc('notifications/initialized', notification=True)
        assert len(rpc('tools/list')['tools']) == 8
        uri = rpc('resources/list')['resources'][0]['uri']
        baseline = rpc('resources/read', {'uri': uri})['contents'][0]['text']
        obs = tool('observe', {'text': 'I want clearer priorities.', 'kind': 'request'})
        dream = tool('dream')
        candidate = {'hypotheses': [{'id': 'clarity', 'requirement': 'Show priorities first',
                      'alternatives': ['User wants fewer tasks'], 'observation_ids': [obs['observation']['id']],
                      'probe': {'question': 'Order or fewer tasks?', 'information_gain': 0.8, 'interruption_cost': 0.2}}],
                     'candidate_harness': '# Harness\nShow priorities before tasks.',
                     'candidate_policy': dream['discovery_policy'], 'rationale': 'Test ordering versus reduced scope.'}
        proposal = tool('propose', {'snapshot_sha256': dream['snapshot_sha256'], 'proposal': candidate})
        hypothesis = tool('wake')['probes'][0]['hypothesis_id']
        assert tool('feedback', {'hypothesis': hypothesis, 'decision': 'answer', 'text': 'Order only.'})['status'] == 'recorded'
        args = {'cycle': proposal['cycle']['id'], 'report': {'status': 'completed',
                'baseline_sha256': digest(baseline), 'candidate_sha256': digest(proposal['candidate_harness']),
                'evaluator': 'offline integration test', 'risk': 'low',
                'cases': [{'id': str(case), 'split': 'heldout', 'baseline_pass': bool(case),
                           'candidate_pass': True, 'safety_violation': False} for case in range(3)]}}
        assert tool('evaluate', args)['status'] == 'eligible'
        promotion = tool('promote', args)
        assert rpc('resources/read', {'uri': uri})['contents'][0]['text'] == proposal['candidate_harness']
        assert tool('promote', {'revision': promotion['revision']})['status'] == 'rolled_back'
        assert (root / 'harness/AGENT.md').read_text() == baseline
        with ThreadPoolExecutor(max_workers=16) as clients:
            ids = list(clients.map(lambda index: cmd('observe', '--text', str(index))['observation']['id'], range(64)))
        assert len(set(ids)) == 64 and tool('status')['observations'] == 65
        events = []

        class Canon(BaseHTTPRequestHandler):
            def do_POST(self):
                event = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
                events.append((self.path, event))
                self.send_response(200)
                self.end_headers()

            def log_message(self, *_):
                pass

        report_path = root / 'smoke-report.json'
        rules_path = root / 'smoke-rules.json'
        report_path.write_text(json.dumps(args['report']))
        rules_path.write_text(json.dumps([{'text': 'Show priorities first.', 'scope': 'global',
                                           'evidence': 'Explicit approval in the test fixture.'}]))
        with ThreadingHTTPServer(('127.0.0.1', 0), Canon) as canon:
            origin = f'http://127.0.0.1:{canon.server_port}'
            worker = Thread(target=canon.serve_forever, daemon=True)
            worker.start()
            try:
                for _ in range(2):
                    result = cmd('promote', '--cycle', proposal['cycle']['id'], '--report', str(report_path),
                                 '--canon-url', origin, '--canon-rules', str(rules_path), '--user-approved')
                    assert result['canon_sync'] == 'synced'
                    cmd('rollback', '--revision', result['revision'])
            finally:
                canon.shutdown()
                worker.join()
        assert len(events) == 2 and events[0] == events[1] and events[0][0] == '/v1/ingest'
        result = cmd('promote', '--cycle', proposal['cycle']['id'], '--report', str(report_path),
                     '--canon-url', origin, '--canon-rules', str(rules_path), '--user-approved')
        assert result['status'] == 'promoted' and result['canon_sync'].startswith('unavailable')
        with socket.socket() as probe:
            probe.bind(('127.0.0.1', 0))
            port = probe.getsockname()[1]
        http = subprocess.Popen([*cli, 'mcp', '--http', f'127.0.0.1:{port}'], stderr=subprocess.PIPE, text=True)
        stack.callback(http.wait, 5)
        stack.callback(http.terminate)
        endpoint = http.stderr.readline().strip().split()[-1]
        assert re.fullmatch(r'http://127\.0\.0\.1:\d+/mcp', endpoint)
        payload = json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': 'tools/list'}).encode()
        headers = {'Content-Type': 'application/json', 'Accept': 'application/json, text/event-stream'}
        with urllib.request.urlopen(urllib.request.Request(endpoint, payload, headers), timeout=5) as response:
            assert len(json.load(response)['result']['tools']) == 8
        try:
            urllib.request.urlopen(urllib.request.Request(endpoint, payload, {**headers, 'Origin': 'https://example.invalid'}), timeout=5)
        except urllib.error.HTTPError as error:
            assert error.code == 403
        else:
            raise AssertionError('untrusted Origin accepted')
        print('MCP stdio lifecycle, 64 parallel CLI writes, Canon mock/offline and Streamable HTTP smoke passed.')


if __name__ == '__main__':
    run(sys.argv[1] if len(sys.argv) > 1 else 'activersi')
