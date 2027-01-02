"""Exercise the real plugin process against a deterministic mock RS host. No live accounts."""
from __future__ import annotations
import argparse
import base64
import copy
import hashlib
import io
import json
import os
from pathlib import Path
import select
import struct
import subprocess
import sys
import time
import threading
import unittest
import wave
from urllib.parse import parse_qsl, urlencode

ROOT=Path(__file__).resolve().parents[1]
BINARY=ROOT/"backend/target/debug/modeltrace-health"
LMFPD=ROOT/"vendor/lmfpd/data"
def raw(v): return json.dumps(v,ensure_ascii=False,separators=(",",":"),allow_nan=False).encode()

def header_value(text):
    return base64.b64encode(text.encode()).decode('ascii')

def model_events(*values, end=False, wire_kind='json', parsed=True):
    events=[]
    for value in values:
        message=raw(value) if wire_kind=='web_socket' else b''
        payload={'kind':wire_kind,'event':None,'data':value if parsed else None}
        if wire_kind=='web_socket':payload['message']=[]
        event=raw({'wire':{'protocol':'openai','payload':payload}})
        events.append(b'GPE2'+struct.pack('>III',len(event),len(message),0)+event+message)
    return {'events':len(events),'end':end},b'HME1'+struct.pack('>I',len(events))+b''.join(struct.pack('>I',len(e)) for e in events)+b''.join(events)

def split_detector(data):
    n=struct.unpack('<I',data[:4])[0];start=(4+n+3)//4*4
    return json.loads(data[4:4+n]),data[start:]
def join_detector(header,planes):
    h=raw(header);out=struct.pack('<I',len(h))+h
    return out+b' '*((-len(out))%4)+planes
def zstd(data):
    """A valid zstd frame made of raw blocks: no system zstd tool needed, and the plugin's real decoder runs."""
    out=bytearray(b'\x28\xb5\x2f\xfd')  # magic
    out+=bytes([0xe0])  # frame header: 8-byte content size + single segment (no window byte), no checksum/dictionary
    out+=struct.pack('<Q',len(data))
    step=128*1024-1
    chunks=[data[i:i+step] for i in range(0,len(data),step)] or [b'']
    for index,chunk in enumerate(chunks):
        header=(len(chunk)<<3)|(0<<1)|(1 if index==len(chunks)-1 else 0)  # raw block, last flag
        out+=header.to_bytes(3,'little')+chunk
    return bytes(out)
def mutate_bank(host,built_at=None,rename=None):
    """Make a consistent new data version: bundle.json and the detector header must agree."""
    bundle=json.loads(host.bank);header,planes=split_detector(host.detector)
    if built_at:bundle['built_at']=built_at;header['bank_built_at']=built_at
    if rename:
        old,new=rename
        for m in bundle['models']:
            if m['id']==old:m['id']=new;m['display_name']=new
        header['model_ids']=[new if i==old else i for i in header['model_ids']]
    host.bank=raw(bundle);host.detector=join_detector(header,planes)
def model_reply(count=330):
    # Alternating low/high values: passes lm-detector's language-model sequence check.
    return ','.join(str((i*137)%177+1 if i%2==0 else 178+(i*89)%178) for i in range(count))

class Host:
    def __init__(self, binary=None, state=None, protocol_version=9, call_chunk_bytes=0):
        if binary is None:binary=BINARY
        self.protocol_version=protocol_version
        self.send_lock=threading.Lock();self.timers=[]
        self.scheduling=[];self.pending_callbacks={};self.schedule_epochs={};self.suspended=set()
        self.call_replies={}
        self.state={} if state is None else state
        self.enabled=True;self.streams={};self.executions=[];self.closes=0;self.fail_model=False;self.fail_download=False
        self.identity="original";self.model_like=True;self.bank=(LMFPD/"bundle.json").read_bytes();self.detector=(LMFPD/"shared_detector.bin").read_bytes()
        self.disable_calls=0;self.fail_disable=False;self.sequence=1
        self.fail_put=None;self.model_read_delay=0;self.model_response_delay=0;self.callback_response_delay=0
        self.additional_accounts=[];self.error_logs=[];self.error_log_queries=[];self.fail_error_log=False
        self.groups=[{'id':'group-test','name':'测试组'},{'id':'group-degraded','name':'降智隔离组'}]
        self.memberships=['group-test'];self.move_calls=0;self.fail_move=False;self.ignore_move=False;self.updates=[]
        env=os.environ.copy()
        self.chunk_bytes=call_chunk_bytes
        self.hold_continuations=False
        env.pop('CPR_RPC_CALL_CHUNK_V1',None)
        if self.chunk_bytes:env['CPR_RPC_CALL_CHUNK_V1']=str(self.chunk_bytes)
        command=[str(binary)]
        self.process=subprocess.Popen(command,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env)
        contributes={name:{'id':'personal.modeltrace-health.'+name,'version':version,'stages':[name]} for name,version in [('management',2),('maintenance',1)]}
        manifest = Path(binary).parent.parent / 'plugin.json'
        if not manifest.is_file(): manifest = ROOT / 'plugin.json'
        declared=json.loads(manifest.read_text())['contributes']
        if 'observer' in declared:
            contributes['observer']={'id':'personal.modeltrace-health.observer','version':2,'stages':['observation']}
        if 'scheduler' in declared:
            contributes['scheduler']={'id':'personal.modeltrace-health.scheduler','version':declared['scheduler']['version'],'stages':['scheduling']}
        if 'middleware' in declared:
            # Upgrade tests start both the old and the new package with their own contract.
            middleware=declared['middleware']
            contributes['middleware']={'id':'personal.modeltrace-health.middleware',
                                       'version':middleware['version'],'stages':middleware['stages']}
        self.send({'type':'hello','handshake':{'protocol_version':protocol_version,'artifact_sha256':'a'*64,'plugin_id':'personal.modeltrace-health','instance_id':'test','generation':1,'incarnation':'test-run','contributes':contributes}}, {})
        if self.chunk_bytes:
            assert self.read_exact(8)==b'CMX1'+struct.pack('>I',self.chunk_bytes)
        ready,_,_=self.receive();assert ready['type']=='ready',ready
        if protocol_version==9:
            assert ready['protocol_version']==9 and ready['incarnation']=='test-run',ready
        self.call_budgets=ready.get('call_budgets',{})

    def send(self,meta,data=None,payload=b''):
        meta=copy.deepcopy(meta)
        context=b''
        # Older packages in upgrade_smoke keep the v7 header layout.
        if self.protocol_version==9:
            if meta['type']=='hello':
                data=dict(meta.pop('handshake'),configuration=data)
            elif meta['type']=='call':
                context=raw(meta.pop('context'))
                meta['context_bytes']=len(context)
            elif meta['type']=='error':
                data=meta.pop('error')
                response=data.pop('response',None)
                if response is not None:
                    content_type=response.get('content_type')
                    headers=response['headers']
                    body=response['body']
                    data['response']=dict(status=response['status'],content_type_bytes=None if content_type is None else len(content_type),
                                          headers=[dict(name=k,value_bytes=len(v)) for k,v in headers],
                                          body_bytes=len(body))
                    payload=(content_type or b'')+b''.join(v for _,v in headers)+body
        encoded=b'' if data is None else raw(data)
        if encoded:meta['data_bytes']=len(encoded)
        head=raw(meta)
        assert 0<len(head)<=65536
        with self.send_lock:
            size=self.chunk_bytes if meta['type']=='call' and self.chunk_bytes else max(1,len(payload))
            # The header still advertises the complete call. Only the payload is split.
            prefix=struct.pack('>IQ',len(head),len(context)+len(encoded)+len(payload))
            self.process.stdin.write(prefix+head+context+encoded+payload[:size])
            if not self.hold_continuations:
                for offset in range(size,len(payload),size):
                    self.process.stdin.write(struct.pack('>IQ',0,meta['id'])+payload[offset:offset+size])
            self.process.stdin.flush()

    def read_exact(self,n):
        out=b''
        while len(out)<n:
            if not select.select([self.process.stdout],[],[],max(35,getattr(self,'receive_timeout',35)))[0]:raise AssertionError('Plugin RPC timed out')
            chunk=os.read(self.process.stdout.fileno(),n-len(out))
            if not chunk:raise AssertionError('Plugin stopped: '+self.process.stderr.read().decode()[:1000])
            out+=chunk
        return out

    def receive(self):
        read=self.read_exact
        while True:
            a,b=struct.unpack('>IQ',read(12))
            assert 0<a<=65536
            meta=json.loads(read(a));body=read(b);d=meta.get('data_bytes',0);r=meta.get('request_context_bytes',0)
            kind=meta['type']
            if self.protocol_version==9:
                assert 'context_bytes' not in meta and r==0 and 0<=d<=b, meta
                if kind in ('callback','result','error'):assert d>0,meta
                elif kind=='end':assert meta['data_bytes']==b==0,body
                elif kind=='stream':assert d==0 and b>0,meta
                else:assert b==0,meta
            if kind in ('suspend','resume','callback_consumed'):
                assert self.protocol_version >= 7, meta
                self.scheduling.append(meta)
                if kind=='suspend':
                    identity=meta['id'];epoch=meta['epoch']
                    assert identity not in self.suspended, meta
                    assert epoch==self.schedule_epochs.get(identity,0)+1, meta
                    self.schedule_epochs[identity]=epoch;self.suspended.add(identity)
                elif kind=='resume':
                    identity=meta['id']
                    assert identity in self.suspended and meta['epoch']==self.schedule_epochs[identity], meta
                    self.suspended.remove(identity)
                    self.send({'type':'resumed','id':identity,'epoch':meta['epoch']})
                else:
                    assert self.pending_callbacks.pop(meta['id'])==meta['parent_id'], meta
                continue
            if kind=='callback' and self.protocol_version >= 7:
                assert meta['id'] not in self.pending_callbacks, meta
                self.pending_callbacks[meta['id']]=meta['parent_id']
            return meta,json.loads(body[r:r+d]) if d else None,body[r+d:]

    def start_call(self,method,params=None,payload=b'',stage='management',timeout_ms=30000):
        i=self.sequence;self.sequence+=2
        self.call_replies[i]=None
        self.receive_timeout=timeout_ms/1000+5
        context={'call_id':i,'instance_id':'test','generation':1,'incarnation':'test-run','stage':stage,'timeout_ms':timeout_ms,'resource_stream':False,'resource_scope_id':f'scope-{i}','request_id':None,'attempt_id':None,'account_id':None,'credential_revision':None}
        if stage=='attempt':
            context.update(resource_stream=True,request_id=params['request_id'],account_id=params['account_id'],attempt_id=params['request_id']+':1')
            if self.protocol_version==9:
                context['request']=dict(method='POST',uri=params['endpoint'],http_version='HTTP/1.1',
                                        headers=params['headers'],peer_addr=None,client_ip=None)
        self.send({'type':'call','id':i,'method':method,'context':context},params or {},payload)
        return i

    def call(self,method,params=None,payload=b'',stage='management',timeout_ms=30000):
        i=self.start_call(method,params,payload,stage,timeout_ms)
        return self.finish_call(i,method)

    def finish_call(self,i,method):
        while True:
            # A concurrent management call may finish before an earlier RPC.
            meta,data,body=self.call_replies[i] or self.receive()
            if meta['type']=='callback':
                is_stream=meta['method']=='host.model.stream_read'
                persistent_delay=self.model_response_delay if is_stream else 0
                delay=persistent_delay or (self.model_read_delay if is_stream else 0)
                if is_stream and not persistent_delay:self.model_read_delay=0 if delay else self.model_read_delay
                try:result,out=self.callback(meta['method'],data,body)
                except SimulatedFault as e:self.send({'type':'error','id':meta['id'],'error':{'code':'rejected','message':str(e),'send_state':'not_sent',**e.fields}})
                else:
                    delay=delay or self.callback_response_delay;self.callback_response_delay=0
                    if delay:
                        timer=threading.Timer(delay,self.send,args=({'type':'result','id':meta['id']},result,out));timer.daemon=True;self.timers.append(timer);timer.start()
                    else:self.send({'type':'result','id':meta['id']},result,out)
                finally:
                    if delay and is_stream and not persistent_delay:self.model_read_delay=delay
            elif meta.get('id')==i:
                del self.call_replies[i]
                if meta['type']=='error':raise AssertionError(data if self.protocol_version==9 else meta['error'])
                if method=='management.handle':
                    assert 200 <= data['status'] <= 599, data
                    assert data['content_type']=='application/json', data
                    assert len(body)<=1024*1024, f'CPR rejects management body: {len(body)} bytes > 1 MiB'
                return data,body
            elif meta['type'] in ('result','error') and self.call_replies[meta['id']] is None:
                self.call_replies[meta['id']]=(meta,data,body)
            else:raise AssertionError(meta)

    def request(self,path,body=None,ok=True):
        path,_,query=path.partition('?');params=dict(parse_qsl(query));merged=None;previous=0
        while True:
            data,payload=self.call('management.handle',{'method':'GET' if body is None else 'POST','path':path,'query':urlencode(params),'content_type':None if body is None else 'application/json','headers':[]},b'' if body is None else raw(body),timeout_ms=self.call_budgets.get('management',30000))
            result=json.loads(payload)
            if ok:assert data['status']==200,result
            else:assert data['status']!=200,result
            page=result.get('pagination')
            if page is None:return result
            if merged is None:merged=result
            else:
                assert merged['pagination']['snapshot']==page['snapshot']
                merged[page['field']].extend(result[page['field']])
            offset=page['nextOffset']
            if offset is None:
                del merged['pagination'];return merged
            assert offset>previous
            previous=offset;params.update(pageOffset=offset,pageSnapshot=page['snapshot'])

    def tick(self,n=1,budget_ms=30000):
        # 旧回归有意保留 30 秒短预算；新预算用例使用 ready 中协商的值。
        for _ in range(n):self.call('plugin.reconcile',stage='maintenance',timeout_ms=budget_ms)

    def stream(self,body):
        s='stream-'+str(len(self.streams));self.streams[s]=[body];return s

    def read_chunk(self,handle,limit):
        assert limit>0
        chunks=self.streams[handle]
        if not chunks:return {'eof':True},b''
        chunk=chunks.pop(0)
        if len(chunk)>limit:chunks.insert(0,chunk[limit:])
        return {'eof':False},chunk[:limit]

    def callback(self,method,p,body):
        if method=='host.state.get':return {'record':copy.deepcopy(self.state.get((p['namespace'],p['key'])))},b''
        if method=='host.state.put':
            key=(p['namespace'],p['key']);previous=self.state.get(key)
            if self.fail_put and self.fail_put(key,p['value']):raise SimulatedFault('state unavailable')
            assert p['expected_version']==(None if previous is None else previous['version']), 'CAS mismatch'
            version=1 if previous is None else previous['version']+1
            assert len(raw(p['value']))<=262144
            self.state[key]={'value':copy.deepcopy(p['value']),'version':version,'schema_version':1};return {'version':version},b''
        if method=='host.state.delete':
            key=(p['namespace'],p['key']);assert self.state[key]['version']==p['expected_version'];del self.state[key];return {'deleted':True},b''
        if method=='host.data.access.check':
            q=json.loads(body)
            assert p=={} and q['upstream_model'] is None and len(q['account_ids'])==1
            return {},raw(dict(schema_version=1,client_key_id=q['client_key_id'],
                               accounts=[dict(account_id=a,allowed=True) for a in q['account_ids']]))
        if method=='host.keys.list':return {'keys':[{'id':'key-test','name':'体检计量','enabled':True}],'next_cursor':None},b''
        if method=='host.models.list':return {'models':['gpt-6.1-sol','gpt-5.6-luna']},b''
        if method=='host.auth.get_runtime':
            account_id=json.loads(body)['account_id']
            assert account_id in ['acct-test',*[a['id'] for a in self.additional_accounts]]
            return {},raw({'account_id':account_id,'provider_id':'openai','credential_revision':1,'name':'account','email':'user@example.com','upstream_user_id':'user','upstream_account_id':self.identity,'plan_type':'plus','authentication_kind':'oauth','enabled':self.enabled,'credential_state':'ready','has_refresh_token':True,'access_token_expires_at_ms':None,'next_refresh_at_ms':None})
        if method=='host.http.dispatch':
            uri=p['uri']
            if uri.startswith('/api/admin/usage/'):
                # Protocol-v4 binaries are used only by the upgrade test. The
                # current plugin must never query platform usage records.
                assert self.protocol_version == 4, 'removed usage lookup was called'
                raise SimulatedFault('usage records unavailable')
            elif uri.startswith('/api/admin/operations/errors?'):
                from urllib.parse import urlparse, parse_qs
                q=parse_qs(urlparse(uri).query);self.error_log_queries.append(q)
                if self.fail_error_log:raise SimulatedFault('error log unavailable')
                assert int(q['pageSize'][0])<=100 and 'startTime' in q, q
                page=int(q['currentPage'][0]);size=int(q['pageSize'][0])
                data={'items':self.error_logs[(page-1)*size:page*size],'currentPage':page,'pageSize':size,'total':len(self.error_logs)}
            elif '/accounts/batch-update' in uri:
                update=json.loads(body);assert update['accountIds']==['acct-test'];self.updates.append(update)
                if 'enabled' in update:
                    assert set(update)=={'accountIds','enabled'} and update['enabled'] is False
                    if self.fail_disable:raise SimulatedFault('permission denied')
                    self.enabled=False;self.disable_calls+=1
                elif 'groupIds' in update:
                    assert set(update)=={'accountIds','groupIds'}
                    assert all(any(g['id']==i for g in self.groups) for i in update['groupIds'])
                    if self.fail_move:raise SimulatedFault('permission denied')
                    self.move_calls+=1
                    if not self.ignore_move:self.memberships=update['groupIds']
                else:raise AssertionError(update)
                data={}
            elif uri.startswith('/api/admin/account-groups/options?'):
                from urllib.parse import urlparse, parse_qs
                page=int(parse_qs(urlparse(uri).query)['page'][0]);items=self.groups[(page-1)*200:page*200]
                data={'items':items,'page':{'page':page,'totalPages':(len(self.groups)+199)//200}}
            elif uri.startswith('/api/admin/accounts/detail?'):
                from urllib.parse import urlparse, parse_qs
                account_id=parse_qs(urlparse(uri).query)['accountId'][0];assert account_id in ['acct-test',*[a['id'] for a in self.additional_accounts]]
                data={'account':{'id':account_id,'groups':[{'id':i,'name':i} for i in self.memberships]}}
            elif uri.startswith('/api/admin/accounts?'):
                data={'items':[{'id':'acct-test','name':'test-account','email':'user@example.com','provider':'openai','authenticationKind':'oauth','enabled':self.enabled,'status':'normal','planType':'plus','groups':[{'id':i,'name':i} for i in self.memberships]}],'total':1}
                data['items'].extend(self.additional_accounts);data['total']=len(data['items'])
            else:raise AssertionError(uri)
            return {'status':200,'version':'HTTP/1.1','headers':[],'body':{'kind':'handle','handle':self.stream(raw({'code':200,'data':data}))},'response':None,'session':False},b''
        if method=='host.http.body_read':
            # CPR 3.70 caps each HTTP body read at 256 KiB, even for a larger upstream frame.
            limit=p['maximum_bytes']
            if self.protocol_version==9:limit=min(limit,256*1024)
            result,chunk=self.read_chunk(p['handle'],limit)
            return dict(result,trailers=None),chunk
        if method=='host.http.body_close':return {},b''
        if method=='host.model.execute_stream':
            self.executions.append((p,json.loads(body)))
            assert p['account_id'] in ['acct-test',*[a['id'] for a in self.additional_accounts]] and p['client_key_id']=='key-test'
            assert p['model']==json.loads(body)['model']
            if self.fail_model:
                raise SimulatedFault('401 authentication failure secret-do-not-display',code='upstream',
                    send_state='sent',http_status=401,details={'kind':'upstream_unavailable',
                    'provider':{'kind':'unauthorized','code':'token_revoked'}})
            return {'request_id':f'request-{len(self.executions)}','stream':'model-stream'},b''
        if method=='host.model.stream_read':
            if self.model_read_delay:time.sleep(self.model_read_delay)
            numbers=model_reply() if self.model_like else ','.join(str(i%355+1) for i in range(330))
            value={'type':'response.completed','response':{'output':[{'content':[{'type':'output_text','text':numbers}]}]}}
            event=raw({'wire':{'protocol':'openai','payload':{'kind':'json','event':None,'data':value}}})
            event=b'GPE2'+struct.pack('>III',len(event),0,0)+event
            return {'events':1,'end':True},b'HME1'+struct.pack('>II',1,len(event))+event
        if method=='host.model.stream_close':self.closes+=1;return {},b''
        if method=='host.http.do_stream':
            url=p['url']
            if self.protocol_version==9:
                assert any(k.lower()=='user-agent' and base64.b64decode(v,validate=True).startswith(b'modeltrace-health/') for k,v in p['headers'])
            elif self.protocol_version >= 5:
                assert all(isinstance(v,list) and all(isinstance(b,int) and 0<=b<=255 for b in v) for _,v in p['headers'])
            if self.fail_download:raise SimulatedFault('network unavailable')
            assert url.startswith(('https://lm.ikale.io/data/','https://cdn.jsdmirror.com/npm/lmfpd-data@latest/')),url
            version=hashlib.sha256(self.detector).hexdigest()
            frame=zstd(self.detector)
            parts={f'shared_detector.bin.{version[:16]}.{i//4194304}.zst':frame[i:i+4194304] for i in range(0,len(frame),4194304)}
            if url.endswith('/bundle.json'):
                bundle=json.loads(self.bank);bundle['files']={'shared_detector.bin':{'parts':list(parts),'bytes':len(frame),'sha256':version}}
                data=raw(bundle)
            else:data=parts[url.split('/')[-1]]
            response={'status':200,'headers':[],'stream':self.stream(data)}
            if self.protocol_version >= 5:response.update(http_version='HTTP/1.1',trailers=[])
            return response,b''
        if method=='host.http.stream_read':
            return self.read_chunk(p['stream'],p['maximum_bytes'])
        if method=='host.http.stream_close':return {},b''
        raise AssertionError('Unhandled host callback: '+method+' '+str(p)[:200])

    def close(self):
        for timer in self.timers:timer.cancel()
        if self.process.poll() is None:
            self.send({'type':'shutdown'})
            try:self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:self.process.kill();self.process.wait()
        self.process.stdin.close();self.process.stdout.close();self.process.stderr.close()

class SimulatedFault(Exception):
    def __init__(self,message,**fields):
        super().__init__(message)
        self.fields=fields

class Integration(unittest.TestCase):
    def setUp(self):
        self.host=Host();self.addCleanup(self.host.close)
        self.host.request('api/banks/builtin',{}) # Most cases isolate probing from cold startup; tested separately below.
    def config(self,**overrides):
        # With one challenge per round lm-detector gives no confidence, so a 100% low-confidence threshold no
        # longer forces retests. Those cases now send a reply that fails the language-model sequence check,
        # which yields no ranking and the same low-confidence retest path.
        if 'lowConfidencePercent' in overrides:self.host.model_like=overrides['lowConfidencePercent']<100
        b=self.host.request('api/bootstrap');c=b['config'];c.update({'keyId':'key-test','retryDelaySeconds':0});c.update(overrides)
        self.host.request('api/config',{'config':c,'revision':b['configRevision']});return c
    def submit(self):return self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':'submit-one'})['submitted'][0]
    def confirmed_config(self, **overrides):
        self.host.request('api/banks/builtin',{})
        cfg=dict(degradedModels=[m['id'] for m in json.loads(self.host.bank)['models']],lowConfidencePercent=0,degradedPercent=0)
        cfg.update(overrides);return self.config(**cfg)

    def test_directory_pages_snapshot_and_live_duty(self):
        self.config()
        h=self.host
        h.additional_accounts=[dict(id=f'a-{i}',name='user',provider='openai',enabled=True,status='normal',groups=[]) for i in range(99)]
        h.additional_accounts[0]['scheduleDuty']='offDuty'
        h.additional_accounts[1]['scheduleDuty']='quotaReached'
        calls=[]
        original=h.callback
        def callback(method,p,body):
            if method=='host.http.dispatch' and p['uri'].startswith('/api/admin/accounts?'):
                query=dict(parse_qsl(p['uri'].split('?')[1]))
                size,page=int(query['pageSize']),int(query['page'])
                calls.append((size,page))
                result,out=original(method,p,body)
                handle=result['body']['handle']
                data=json.loads(h.streams[handle][0])['data']
                data['page']={'total':data.pop('total')}
                data['items']=data['items'][(page-1)*size:page*size]
                h.streams[handle]=[raw({'code':200,'data':data})]
                return result,out
            return original(method,p,body)
        h.callback=callback
        def read(sync,offset=0,refresh=False):
            return h.request(f'api/accounts?sync={sync}&offset={offset}&limit=50&refresh={int(refresh)}')
        self.assertEqual(read('first')['nextOffset'],50)
        self.assertIsNone(read('first',50)['nextOffset'])
        self.assertEqual(calls,[(50,1),(50,2)])
        h.additional_accounts[2]['scheduleDuty']='offDuty'
        self.assertTrue(read('second')['cached'])
        self.assertEqual(len(calls),2)
        self.assertEqual(read('partial',refresh=True)['nextOffset'],50)
        self.assertEqual(len(read('reopen')['accounts']),100)
        # Snapshot was not used for admission, including a newly off-duty account.
        submitted=h.request('api/submit',dict(accountIds=['a-0','a-1','a-2','acct-test'],requestId='mixed'))['submitted']
        self.assertEqual(len(submitted),1)
        self.assertEqual(h.request('api/report?id='+submitted[0])['accountId'],'acct-test')
        self.assertEqual(calls,[(50,1),(50,2),(50,1),(100,1)])

    def test_capacity_reservation_replay_and_interrupted_delete(self):
        self.config()
        original=self.submit()
        h=self.host
        h.close()
        state=copy.deepcopy(h.state)
        control=state['control','main']['value']
        # 2,000 short records below the byte watermark. The oldest ID belongs
        # to the replay and cannot be evicted to make room for the new job.
        seed=state['jobs',original]['value']
        seed.update(status='completed',createdAt=1,finishedAt=2,verdict='no_match')
        for i in range(1,2000):
            key=f'j-cap-{i:04d}'
            job=dict(seed,id=key,accountId=f'prior-{i}',createdAt=i+1,finishedAt=i+2)
            control['jobIds'].append(key)
            state['jobs',key]=dict(value=job,version=1,schema_version=1)
        self.host=h=Host(state=state)
        self.addCleanup(h.close)
        h.additional_accounts=[dict(id='new',name='new',provider='openai',enabled=True,status='normal',groups=[])]
        replay,new=h.request('api/submit',dict(accountIds=['acct-test','new'],requestId='submit-one'))['submitted']
        self.assertEqual(replay,original)
        self.assertNotIn(('jobs','j-cap-0001'),h.state)
        self.assertIn(('jobs',new),h.state)
        self.assertEqual(len(h.state['control','main']['value']['jobIds']),2000)
        callback=h.callback
        deleted=[]
        def interrupt(method,p,body):
            if method=='host.state.delete' and p['namespace']=='jobs':
                if deleted:raise SimulatedFault('interrupted')
                deleted.append(p['key'])
            return callback(method,p,body)
        h.callback=interrupt
        h.request('api/delete',dict(ids=['j-cap-0002','j-cap-0003']),ok=False)
        self.assertEqual(deleted,['j-cap-0002'])
        h.close()
        self.host=Host(state=copy.deepcopy(h.state))
        self.addCleanup(self.host.close)
        self.host.request('api/bootstrap')
        saved=self.host.state
        self.assertEqual(set(saved['control','main']['value']['jobIds']),{key for ns,key in saved if ns=='jobs'})
        self.assertFalse(self.host.executions)

    def test_durable_batch_and_delta_cursor(self):
        self.config()
        h=self.host
        h.additional_accounts=[dict(id='extra',name='extra',provider='openai',enabled=True,status='normal',groups=[])]
        request=dict(accountIds=['acct-test','extra'],requestId='batch-test')
        written=[]
        def fail(key,value):
            if key[0]=='jobs':
                written.append(key)
                return len(written)==2
            return False
        h.fail_put=fail
        h.request('api/submit',request,ok=False)
        state=copy.deepcopy(h.state)
        self.assertEqual(len(state['control','main']['value']['inserting']),2)
        h.close()
        self.host=Host(state=state)
        self.addCleanup(self.host.close)
        h=self.host
        h.additional_accounts=[dict(id='extra',name='extra',provider='openai',enabled=True,status='normal',groups=[])]
        boot=h.request('api/bootstrap')
        self.assertEqual(len(boot['jobs']),2)
        self.assertNotIn('inserting',h.state['control','main']['value'])
        replay=h.request('api/submit',request)['submitted']
        self.assertEqual(replay,[key[1] for key in written])
        # A cancellation changes one row. Deletion must invalidate the cursor.
        h.request('api/config',dict(config=boot['config'],revision=boot['configRevision']))
        before=h.request('api/progress')['revision']
        h.request('api/cancel',dict(id=replay[0]))
        delta=h.request('api/progress?delta=1&since='+before)
        self.assertTrue(delta['delta'])
        self.assertEqual([j['id'] for j in delta['jobs']],replay[:1])
        h.tick()
        before=h.request('api/progress')['revision']
        h.request('api/delete',dict(id=replay[0]))
        full=h.request('api/progress?delta=1&since='+before)
        self.assertFalse(full.get('delta'))
        self.assertEqual([j['id'] for j in full['jobs']],replay[1:])

    def test_preflight_denied_or_mismatched_never_sends_or_disables(self):
        h=self.host
        original=h.callback
        for case in ['denied','wrong-account','wrong-key','unavailable']:
            with self.subTest(case=case):
                self.config(failureRetries=4 if case=='denied' else 0,requestRejectedAction='disable',autoDisable=True)
                def callback(method,p,body):
                    if method!='host.data.access.check':return original(method,p,body)
                    self.assertEqual(json.loads(body),dict(client_key_id='key-test',account_ids=['acct-test'],upstream_model=None))
                    if case=='unavailable':raise SimulatedFault('secret-do-not-display')
                    return {},raw(dict(schema_version=1,client_key_id='other' if case=='wrong-key' else 'key-test',
                        accounts=[dict(account_id='other' if case=='wrong-account' else 'acct-test',allowed=case!='denied')]))
                h.callback=callback
                job=h.request('api/submit',{'accountIds':['acct-test'],'requestId':case})['submitted'][0]
                h.tick()
                report=h.request('api/report?id='+job)
                self.assertEqual((report['status'],report['verdict']),('failed','inconclusive'))
                self.assertEqual(report['attempts'][0]['diagnostics']['kind'],
                                 'key_access_denied' if case=='denied' else 'key_check_failed')
                self.assertFalse(h.executions or h.updates)
                self.assertNotIn('secret-do-not-display',json.dumps(report))

    def test_upgrade_cancels_ambiguous_pending_disable(self):
        self.config(failureRetries=0,requestRejectedAction='disable')
        identity=self.submit()
        self.host.fail_model=True
        self.host.fail_disable=True
        self.host.tick()
        self.host.close()
        state=copy.deepcopy(self.host.state)
        job=state['jobs',identity]['value']
        job.update(disableState='pending',disableError=None)
        job['attempts'][-1]['diagnostics']['kind']='request_rejected'
        self.host=Host(state=state)
        self.addCleanup(self.host.close)
        self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['disableState'],'cancelled')
        self.host.request('api/retry-disable',{'id':identity},ok=False)
        self.assertFalse(self.host.updates or self.host.executions)
        self.assertTrue(self.host.enabled)

    def test_host_rejections_do_not_disable(self):
        self.config(failureRetries=0,requestRejectedAction='disable',autoDisable=True)
        h=self.host
        original=h.callback
        for index,(details,status,kind) in enumerate([
                ({'kind':'unauthorized'},401,'request_rejected'),
                ({'kind':'invalid_request'},400,'request_rejected'),
                ({'kind':'no_available_provider','diagnostic':{'code':'account_policy_filtered'}},403,'policy_denied'),
                ({'kind':'upstream_unavailable','diagnostic':{'code':'account_policy_unavailable'}},503,'policy_unavailable'),
                ({'kind':'budget_exhausted'},403,'budget_exhausted'),
                ({'kind':'key_concurrency_limited'},429,'key_limited'),
                ({'kind':'account_pool_quota_exhausted'},429,'quota_exhausted'),
                ({'kind':'upstream_unavailable','provider':{'kind':'unauthorized','code':'token_revoked'}},401,'request_rejected'),
                ({},None,'upstream_failure')]):
            def callback(method,p,body):
                if method=='host.model.execute_stream':
                    raise SimulatedFault('401 authentication failure token_revoked secret-do-not-display',
                                         http_status=status,details=details)
                return original(method,p,body)
            h.callback=callback
            job=h.request('api/submit',{'accountIds':['acct-test'],'requestId':f'reject-{index}'})['submitted'][0]
            h.tick()
            report=h.request('api/report?id='+job)
            self.assertEqual(report['attempts'][0]['diagnostics']['kind'],kind)
            self.assertEqual(report['disableState'],'none')
            self.assertNotIn('secret-do-not-display',json.dumps(report))
            self.assertFalse(h.updates)

    def test_adaptive_queue_pressure_and_fallback(self):
        h=self.host
        ids=['acct-test','acct-two']
        h.additional_accounts=[dict(id=ids[1],name='two',provider='openai',enabled=True,status='normal',groups=[])]
        original=h.callback
        h.model_response_delay=0.15
        for case in ['key','reserved','in-flight','unknown','unavailable','fixed']:
            self.config(adaptiveConcurrency=case!='fixed',maxConcurrency=2,lowConfidencePercent=0,degradedPercent=100)
            queries=[]
            pending=[]
            def callback(method,p,body):
                if method=='host.http.dispatch' and p['uri']=='/api/admin/queues':
                    queries.append(json.loads(body))
                    if case=='unavailable':raise SimulatedFault('queues unavailable')
                    unknown=dict(waiting=None,inFlight=None)
                    data=dict(accounts=[dict(accountId=i,ordinary=unknown,
                        reserved=dict(waiting=int(case=='reserved'),inFlight=None)) for i in ids],
                        clientKeys=[dict(clientKeyId='key-test',waiting=int(case=='key'),inFlight=2 if case=='in-flight' else None)])
                    return dict(status=200,version='HTTP/1.1',headers=[],response=None,session=False,
                        body=dict(kind='handle',handle=h.stream(raw(dict(code=200,message='OK',data=data))))),b''
                if method=='host.model.execute_stream':
                    pending.append(sum(v['value'].get('pendingProbe',False) for (ns,_),v in h.state.items() if ns=='jobs'))
                return original(method,p,body)
            h.callback=callback
            h.request('api/submit',{'accountIds':ids,'requestId':case})
            h.tick()
            self.assertEqual(queries,[] if case=='fixed' else [dict(accountIds=ids,clientKeyIds=['key-test'])])
            self.assertEqual(len(pending),2)
            self.assertEqual(max(pending),1 if case in ['key','reserved','in-flight'] else 2,case)

    def test_adaptive_retry_respects_server_delay(self):
        self.config(adaptiveConcurrency=True,failureRetries=2,retryDelaySeconds=0)
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                raise SimulatedFault('busy',code='upstream',http_status=503,details={
                    'kind':'upstream_unavailable','code':'server_is_overloaded','retry_after_ms':360000})
            return original(method,p,body)
        self.host.callback=callback
        self.submit()
        start=int(time.time()*1000)
        self.host.tick()
        job=self.host.request('api/progress')['jobs'][0]
        self.assertGreaterEqual(job['nextAt'],start+360000)
        self.assertEqual(len(self.host.executions),1)

    def test_shift_change_stops_unsent_retry(self):
        self.config(failureRetries=4,requestRejectedAction='disable')
        identity=self.submit()
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.execute_stream':
                raise SimulatedFault('none',code='upstream',details={'kind':'no_available_provider','code':'no_available_provider'})
            if method=='host.http.dispatch' and p['uri'].startswith('/api/admin/accounts/quota?'):
                data={'account':{'id':'acct-test','scheduleDuty':'offDuty'}}
                return {'status':200,'version':'HTTP/1.1','headers':[],'body':{'kind':'handle','handle':self.host.stream(raw({'code':200,'data':data}))},'response':None,'session':False},b''
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'cancelled')
        self.assertEqual(len(report['attempts']),1)
        self.assertIn('非当班',report['message'])
        self.assertTrue(self.host.enabled)

    def test_defaults_and_saved_v13_config_survive_upgrade(self):
        fresh=self.host.request('api/bootstrap')['config']
        self.assertEqual([fresh[k] for k in ['lowConfidencePercent','degradedPercent','confirmationRounds','lowConfidenceRetries','retryDelaySeconds','retentionDays','retentionPerAccount']],[20,90,1,1,10,3,10])
        saved=self.config(lowConfidencePercent=60,degradedPercent=80,confirmationRounds=3,lowConfidenceRetries=2,retryDelaySeconds=30,timeoutSeconds=999)
        self.host.close();state=copy.deepcopy(self.host.state)
        for key in ['autoMoveGroup','targetGroupId']:state[('control','main')]['value']['config'].pop(key)
        self.host=Host(state=state);self.addCleanup(self.host.close)
        loaded=self.host.request('api/bootstrap')['config']
        for key in saved:
            if key not in ['autoMoveGroup','targetGroupId']:self.assertEqual(loaded[key],saved[key])
        self.assertFalse(loaded['autoMoveGroup']);self.assertEqual(loaded['targetGroupId'],'')

    def test_legacy_config_and_null_score_history_survive_restart(self):
        cfg=self.config(reasoningEffort='low')
        identity=self.submit()
        self.host.tick(2)
        self.host.close()
        state=copy.deepcopy(self.host.state)
        control=state[('control','main')]['value']
        control['config']['detectionMode']='fingerprint'
        history=state[('jobs',identity)]['value']
        history['config']['detectionMode']='fingerprint'
        expected=history['rounds'][0]['score']['prediction']
        for status in ['completed','queued','running']:
            record=copy.deepcopy(state[('jobs',identity)])
            job=record['value']
            job.update(id=status,status=status,bankHash=None,bankCommit=None)
            job['config'].update(detectionMode='effort_injection',reasoningEffort='disabled')
            job['rounds'][0]['score']=None
            if status=='completed':
                job.update(verdict='degraded',disableState='pending',groupState='pending')
            else:
                job.update(verdict='',finishedAt=None,rounds=[])
            state[('jobs',status)]=record
            control['jobIds'].append(status)
        for _ in range(2):
            self.host=Host(state=state);self.addCleanup(self.host.close)
            b=self.host.request('api/bootstrap')
            self.assertEqual(b['config'],cfg)
            summary={j['id']:j for j in b['jobs']}
            self.assertEqual(summary[identity]['prediction'],expected)
            self.assertIsNone(summary['completed']['prediction'])
            self.assertIsNone(summary['completed']['probability'])
            self.assertEqual(summary['running']['status'],'interrupted')
            self.assertEqual(summary['queued']['status'],'interrupted')
            self.host.tick()
            report=self.host.request('api/report?id=completed')
            self.assertIsNone(report['rounds'][0]['score'])
            self.assertEqual(report['verdict'],'degraded')
            self.assertEqual((report['disableState'],report['groupState']),('cancelled','cancelled'))
            self.assertFalse(self.host.executions)
            self.assertFalse(self.host.updates)
            self.host.close()
            state=copy.deepcopy(self.host.state)

    def test_legacy_config_import_keeps_strict_validation(self):
        cfg=self.config()
        for mode in ['fingerprint','effort_injection']:
            old=dict(cfg,detectionMode=mode)
            self.assertEqual(self.host.request('api/config/preview',{'config':old})['config'],cfg)
        for invalid in [dict(cfg,detectionMode='other'),dict(cfg,reasoningEffort='disabled'),dict(old,extra=True)]:
            self.host.request('api/config/preview',{'config':invalid},ok=False)

    def test_config_import_preview_validates_without_applying(self):
        before=self.host.request('api/bootstrap');old=copy.deepcopy(before['config'])
        old.update(lowConfidencePercent=60,confirmationRounds=3)
        for key in ['autoMoveGroup','targetGroupId']:old.pop(key)
        preview=self.host.request('api/config/preview',{'config':old})['config']
        self.assertEqual(preview['confirmationRounds'],3);self.assertFalse(preview['autoMoveGroup'])
        after=self.host.request('api/bootstrap');self.assertEqual(before['config'],after['config']);self.assertEqual(before['configRevision'],after['configRevision'])
        for bad in [{'degradedPercent':101},{'unknownField':True},{'confirmationRounds':0},{'autoMoveGroup':True},{'failureRetries':100},{'failureRetries':-1},{'failureRetries':1.5},{'requestRejectedAction':'unknown'}]:
            cfg=copy.deepcopy(before['config']);cfg.update(bad)
            self.host.request('api/config/preview',{'config':cfg},ok=False)
        self.assertEqual(self.host.request('api/bootstrap')['config'],before['config'])

    def test_config_rejects_bank_switch_during_key_validation(self):
        self.config()
        before=self.host.request('api/bootstrap')
        mutate_bank(self.host,built_at='2026-12-18T00:00:00Z')
        self.host.request('api/banks/check',{})
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.keys.list':
                self.host.callback=original
                bank=self.host.request('api/banks/apply',{})['active']
                self.assertNotEqual(bank['hash'],before['banks']['active']['hash'])
            return original(method,p,body)
        self.host.callback=callback
        changed=dict(before['config'],retentionPerAccount=3)
        conflict=self.host.request('api/config',{'config':changed,'revision':before['configRevision']},ok=False)
        self.assertIn('指纹库已切换',conflict['error']['message'])
        self.assertEqual(self.host.request('api/bootstrap')['config'],before['config'])

    def test_config_rechecks_revision_after_concurrent_key_validation(self):
        self.config()
        before=self.host.request('api/bootstrap')
        revision=before['configRevision']
        newer=dict(before['config'],skipDetectConfirm=True)
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.keys.list':
                # Commit the second edit before the first key lookup returns.
                self.host.callback=original
                result=self.host.request('api/config',{'config':newer,'revision':revision})
                self.assertEqual(result['revision'],revision+1)
            return original(method,p,body)
        self.host.call_budgets['management']=6000
        self.host.callback=callback
        older=dict(before['config'],retentionPerAccount=3)
        conflict=self.host.request('api/config',{'config':older,'revision':revision},ok=False)
        self.assertIn('配置已由其他页面更新',conflict['error']['message'])
        after=self.host.request('api/bootstrap')
        self.assertEqual(after['configRevision'],revision+1)
        self.assertEqual(after['config'],newer)
        self.assertEqual(self.host.state[('control','main')]['value']['config'],newer)

    def test_empty_groups_and_group_pagination(self):
        self.host.groups=[{'id':f'group-{i}','name':f'组{i}'} for i in range(201)]
        groups=self.host.request('api/bootstrap')['groups'];self.assertEqual(len(groups),201)
        self.config(autoMoveGroup=True,targetGroupId='group-200')
        cfg=self.host.request('api/bootstrap');cfg['config']['targetGroupId']='deleted'
        self.host.request('api/config',{'config':cfg['config'],'revision':cfg['configRevision']},ok=False)

    def test_disable_and_move_independent_combinations(self):
        for disable,move in [(False,False),(True,False),(False,True),(True,True)]:
            with self.subTest(disable=disable,move=move):
                if self.host.executions:self.host.close();self.host=Host();self.addCleanup(self.host.close)
                self.confirmed_config(autoDisable=disable,autoMoveGroup=move,targetGroupId='group-degraded')
                identity=self.submit();self.host.tick()
                before=self.host.request('api/report?id='+identity)
                self.assertEqual(before['verdict'],'degraded');self.assertEqual(len(before['rounds']),1)
                report=self.host.request('api/report?id='+identity)
                self.assertEqual(report['disableState'],'disabled' if disable else 'none')
                self.assertEqual(report['groupState'],'moved' if move else 'none')
                self.assertEqual(self.host.enabled,not disable);self.assertEqual(self.host.move_calls,int(move));self.assertEqual(len(self.host.executions),1)
                if move:self.assertEqual(self.host.memberships,['group-degraded'])

    def test_already_in_target_group_skips_redundant_move(self):
        self.host.memberships=['group-degraded']
        self.confirmed_config(autoMoveGroup=True,targetGroupId='group-degraded')
        identity=self.submit();self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['verdict'],'degraded')
        self.assertEqual(report['groupState'],'moved')
        self.assertNotIn('移组失败',report['message'])
        self.assertEqual(self.host.move_calls,0)
        self.assertEqual(self.host.memberships,['group-degraded'])

    def test_action_failure_does_not_block_other_action_or_reprobe(self):
        for failure in ['disable','move']:
            with self.subTest(failure=failure):
                if self.host.executions:self.host.close();self.host=Host();self.addCleanup(self.host.close)
                self.confirmed_config(autoDisable=True,autoMoveGroup=True,targetGroupId='group-degraded')
                identity=self.submit();setattr(self.host,'fail_'+failure,True);self.host.tick(3)
                report=self.host.request('api/report?id='+identity)
                self.assertEqual(report['disableState'],'failed' if failure=='disable' else 'disabled')
                self.assertEqual(report['groupState'],'failed' if failure=='move' else 'moved')
                field='disableState' if failure=='disable' else 'groupState'
                self.assertEqual(self.host.request('api/bootstrap')['jobs'][0][field],'failed')
                setattr(self.host,'fail_'+failure,False)
                self.host.request('api/retry-'+('disable' if failure=='disable' else 'group'),{'id':identity})
                report=self.host.request('api/report?id='+identity)
                self.assertEqual(report['disableState'],'disabled');self.assertEqual(report['groupState'],'moved');self.assertEqual(len(self.host.executions),1)
                self.assertEqual(self.host.request('api/bootstrap')['jobs'][0][field],report[field])

    def test_move_verification_retry_is_idempotent_and_uses_snapshot(self):
        self.confirmed_config(autoMoveGroup=True,targetGroupId='group-degraded');identity=self.submit()
        self.config(autoMoveGroup=False,targetGroupId='group-test')
        self.host.ignore_move=True;self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['groupState'],'failed')
        self.host.ignore_move=False;self.host.memberships=['group-degraded']
        self.host.request('api/retry-group',{'id':identity})
        self.assertEqual(self.host.request('api/report?id='+identity)['groupState'],'moved');self.assertEqual(self.host.move_calls,1);self.assertTrue(self.host.enabled)

    def test_deleted_group_and_identity_change_prevent_mutations(self):
        for changed in ['group','identity']:
            with self.subTest(changed=changed):
                if self.host.executions:self.host.close();self.host=Host();self.addCleanup(self.host.close)
                self.confirmed_config(autoDisable=False,autoMoveGroup=True,targetGroupId='group-degraded')
                identity=self.submit();original=self.host.callback
                def callback(method,p,body):
                    if method=='host.state.put' and p['namespace']=='jobs' and p['value'].get('groupState')=='pending':
                        if changed=='group':self.host.groups=self.host.groups[:1]
                        else:self.host.identity='replaced'
                    return original(method,p,body)
                self.host.callback=callback
                self.host.tick();self.assertEqual(self.host.request('api/report?id='+identity)['groupState'],'failed');self.assertEqual(self.host.updates,[])

    def test_interrupted_move_requires_retry_without_duplicate_update(self):
        self.confirmed_config(autoMoveGroup=True,targetGroupId='group-degraded');identity=self.submit()
        self.host.fail_put=lambda key,value:key[0]=='jobs' and value.get('groupState')=='moved'
        with self.assertRaises(AssertionError):self.host.tick()
        self.host.fail_put=None;self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['groupState'],'failed')
        self.host.request('api/retry-group',{'id':identity})
        self.assertEqual(self.host.request('api/report?id='+identity)['groupState'],'moved');self.assertEqual(self.host.move_calls,1);self.assertEqual(len(self.host.executions),1)

    def test_no_actions_for_non_degraded_verdict(self):
        self.config(autoDisable=True,autoMoveGroup=True,targetGroupId='group-degraded',lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.host.tick(3)
        report=self.host.request('api/report?id='+identity)
        self.assertNotEqual(report['verdict'],'degraded');self.assertEqual(self.host.updates,[])

    def test_cold_preparation_does_not_shorten_25_second_probe(self):
        self.host.close();self.host=Host();self.addCleanup(self.host.close)
        self.config(lowConfidencePercent=0,degradedPercent=100);identity=self.submit()
        original=self.host.callback;delayed=[]
        def callback(method,p,body):
            if method=='host.state.put' and p['namespace']=='jobs' and p['value'].get('challenges') and not p['value'].get('pendingProbe') and not delayed:
                delayed.append(True);time.sleep(3)
            return original(method,p,body)
        self.host.callback=callback;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['progress']['stage'],'waiting_request');self.assertEqual(report['roundAttempts'],0);self.assertEqual(self.host.executions,[])
        self.host.model_read_delay=25;self.host.tick();self.host.model_read_delay=0
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(len(report['attempts']),1);self.assertIsNone(report['attempts'][0]['error']);self.assertFalse(report['pendingProbe'])
        if report['status']=='running':self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed');self.assertEqual(len(self.host.executions),1)

    def configuration_fault(self, state, *, retry=False, **details):
        self.config(detectionMethod='audio',failureRetries=1,adaptiveConcurrency=False)
        identity=self.submit()
        original=self.host.callback
        calls=[]
        def callback(method,p,body):
            if method=='host.model.execute_stream':
                calls.append(method)
                raise SimulatedFault('configuration unavailable',code='fault',send_state=state,
                                     details=dict(kind='runtime_configuration_unavailable',**details))
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick(budget_ms=180000)
        self.assertEqual(len(calls),1)
        self.host.tick(budget_ms=180000)
        self.assertEqual(len(calls),2 if retry else 1)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'failed')
        return report['attempts'][0]['diagnostics']['kind']

    def test_configuration_fault_not_sent(self):
        self.configuration_fault('not_sent',retry=True)

    def test_configuration_fault_gateway_null_diagnostic(self):
        # The gateway serializes absent optional fields as JSON null.
        self.configuration_fault('not_sent',retry=True,type=None,code=None,
                                 retry_after_ms=None,diagnostic=None)

    def test_configuration_fault_with_diagnostic_is_terminal(self):
        self.configuration_fault('not_sent',diagnostic={'code':'upstream_failure'})

    def test_configuration_fault_policy_denial_is_terminal(self):
        kind=self.configuration_fault('not_sent',code='policy_denied',diagnostic=None)
        self.assertEqual(kind,'policy_denied')

    def test_configuration_fault_ambiguous(self):
        self.configuration_fault('ambiguous')

    def test_configuration_fault_sent(self):
        self.configuration_fault('sent')

    def test_host_budget_timeouts_use_configured_retries_with_diagnostics(self):
        self.config(failureRetries=1);identity=self.submit();original=self.host.callback;seen=set()
        def callback(method,p,body):
            if method=='host.model.stream_read' and len(self.host.executions) not in seen:
                seen.add(len(self.host.executions));self.host.model_read_delay=20
                value={'type':'response.output_text.delta','delta':'1,2,3,'}
                event=raw({'wire':{'protocol':'openai','payload':{'kind':'json','event':None,'data':value}}})
                event=b'GPE2'+struct.pack('>III',len(event),0,0)+event
                return {'events':1,'end':False},b'HME1'+struct.pack('>II',1,len(event))+event
            return original(method,p,body)
        self.host.callback=callback
        for _ in range(6):
            self.host.model_read_delay=0;self.host.tick(budget_ms=10000)
            if self.host.request('api/report?id='+identity)['status']=='failed':break
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'failed');self.assertEqual(len(report['attempts']),2);self.assertIn('部分结果未通过样本校验',report['message'])
        for attempt in report['attempts']:
            self.assertEqual(attempt['diagnostics']['kind'],'host_budget_timeout');self.assertGreater(attempt['diagnostics']['receivedBytes'],0)
            self.assertGreater(attempt['diagnostics']['budgetMs'],8800);self.assertLessEqual(attempt['diagnostics']['budgetMs'],9400)
        self.host.tick();self.assertEqual(len(self.host.executions),2)

    def test_configured_timeout_keeps_five_attempt_limit(self):
        self.config(timeoutSeconds=1);identity=self.submit();self.host.model_read_delay=2;self.host.tick(5)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'failed');self.assertEqual(len(report['attempts']),5)
        self.assertTrue(all(a['diagnostics']['kind']=='request_timeout' for a in report['attempts']))

    def test_timeout_accepts_valid_partial_output_and_separates_reasoning(self):
        self.config(timeoutSeconds=1,lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();original=self.host.callback;sent=[]
        text=model_reply(240)+',35'
        def callback(method,p,body):
            if method=='host.model.stream_read' and not sent:
                sent.append(True);self.host.model_read_delay=2
                return model_events({'type':'response.reasoning_text.delta','delta':'推理内容'},
                                    {'type':'response.output_text.delta','delta':text})
            return original(method,p,body)
        self.host.callback=callback;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertIsNone(report['attempts'][0]['error'])
        d=report['attempts'][0]['diagnostics']
        self.assertTrue(d['partial']);self.assertEqual(d['kind'],'request_timeout')
        self.assertEqual(d['outputBytes'],len(text.encode()));self.assertEqual(d['reasoningBytes'],12)
        self.assertGreater(d['receivedBytes'],d['outputBytes']+d['reasoningBytes'])
        self.assertEqual(report['status'],'completed');self.assertEqual(self.host.closes,1)
        self.assertEqual(len(self.host.executions),1)

    def test_host_timeout_persists_partial_sample_and_scores_without_reprobe(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();original=self.host.callback;sent=[]
        def callback(method,p,body):
            if method=='host.model.stream_read' and not sent:
                sent.append(True);self.host.model_read_delay=20
                return model_events({'type':'response.output_text.delta','delta':'12,34,56,'*80})
            return original(method,p,body)
        self.host.callback=callback;self.host.tick(budget_ms=10000)
        report=self.host.request('api/report?id='+identity)
        if report['status']=='running':
            # A durable receipt or validated sample can wait for the next callback.
            saved=self.host.state[('jobs',identity)]['value']
            self.assertTrue(saved.get('pendingOutcome') or saved['samples'])
            self.assertFalse(report['pendingProbe']);self.assertIn(report['progress']['stage'],('waiting_validation','waiting_score'))
            self.host.tick();report=self.host.request('api/report?id='+identity)
        self.assertTrue(report['attempts'][0]['diagnostics']['partial']);self.assertIsNone(report['attempts'][0]['error'])
        self.assertEqual(report['status'],'completed')
        self.assertEqual(len(report['rounds']),1)
        self.host.model_read_delay=0;self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        self.assertEqual(len(self.host.executions),1)

    def test_reasoning_only_timeout_never_becomes_sample(self):
        self.config(timeoutSeconds=1,autoDisable=True,autoMoveGroup=True,targetGroupId='group-degraded')
        identity=self.submit();original=self.host.callback;sent=[]
        def callback(method,p,body):
            if method=='host.model.stream_read' and not sent:
                sent.append(True);self.host.model_read_delay=2
                return model_events({'type':'response.reasoning_summary_text.delta','delta':'12,34,56,'*100})
            return original(method,p,body)
        self.host.callback=callback;self.host.tick()
        report=self.host.request('api/report?id='+identity);d=report['attempts'][0]['diagnostics']
        self.assertEqual(d['outputBytes'],0);self.assertGreater(d['reasoningBytes'],0)
        self.assertIsNotNone(report['attempts'][0]['error']);self.assertEqual(self.host.state[('jobs',identity)]['value']['samples'],[])
        self.assertEqual(self.host.disable_calls+self.host.move_calls,0)

    def test_partial_eof_and_output_limit_use_sample_validation_but_failure_does_not(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        original=self.host.callback
        for index,termination in enumerate(['eof','limit','short','failed','filtered','malformed']):
            with self.subTest(termination=termination):
                identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':f'partial-{index}'})['submitted'][0]
                def callback(method,p,body):
                    if method=='host.model.stream_read':
                        text='12,34,' if termination=='short' else '12,34,56,'*80
                        delta={'type':'response.output_text.delta','delta':text}
                        if termination=='limit':return model_events(delta,{'type':'response.incomplete','response':{'incomplete_details':{'reason':'max_output_tokens'}}},end=True)
                        if termination=='failed':return model_events(delta,{'type':'response.failed'},end=True)
                        if termination=='filtered':return model_events(delta,{'type':'response.incomplete','response':{'incomplete_details':{'reason':'content_filter'}}},end=True)
                        if termination=='malformed':return {'events':2,'end':True},model_events(delta,end=True)[1]
                        return model_events(delta,end=True)
                    return original(method,p,body)
                self.host.callback=callback
                # Cold preparation can yield to preserve the full request
                # window, especially while artifact checks run concurrently.
                for _ in range(3):
                    self.host.tick();report=self.host.request('api/report?id='+identity)
                    if report['attempts']:break
                if termination in ['eof','limit']:
                    if report['status']=='running' and report['attempts'] and report['attempts'][0]['error'] is None:
                        self.host.tick();report=self.host.request('api/report?id='+identity)
                    self.assertEqual(report['status'],'completed');self.assertTrue(report['attempts'][0]['diagnostics']['partial'])
                else:
                    self.host.request('api/cancel',{'id':identity})
                    self.assertIsNotNone(report['attempts'][0]['error']);self.assertEqual(report['rounds'],[])

    def test_websocket_metadata_then_completion_with_or_without_parsed_data(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        original=self.host.callback
        for parsed in [True,False]:
            with self.subTest(parsed=parsed):
                identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':f'ws-{parsed}'})['submitted'][0]
                reads=[]
                text='12,34,56,'*80
                def callback(method,p,body):
                    if method=='host.model.stream_read':
                        reads.append(True)
                        if len(reads)==1:
                            return model_events({'type':'codex.response.metadata','headers':{'x-models-etag':'test'}},wire_kind='web_socket',parsed=parsed)
                        if len(reads)>2:
                            self.assertEqual(len(reads),3)
                            return model_events(end=True)
                        return model_events({'type':'response.reasoning_summary_text.delta','delta':'推理'},
                                            {'type':'response.output_text.delta','delta':text},
                                            {'type':'response.completed','response':{'output':[{'content':[{'type':'output_text','text':text}]}]}},
                                            wire_kind='web_socket',parsed=parsed)
                    return original(method,p,body)
                self.host.callback=callback;self.host.tick()
                report=self.host.request('api/report?id='+identity)
                self.assertEqual(report['status'],'completed');self.assertEqual(len(reads),3)
                self.assertEqual(self.host.closes,0)
                self.assertEqual(len(report['attempts']),1);self.assertIsNone(report['attempts'][0]['error'])
                d=report['attempts'][0]['diagnostics']
                self.assertEqual(d['kind'],'completed');self.assertEqual(d['outputBytes'],len(text.encode()))
                self.assertEqual(d['reasoningBytes'],len('推理'.encode()));self.assertGreater(d['receivedBytes'],d['outputBytes'])
                self.assertEqual(len(report['rounds']),1)

    def test_websocket_failure_is_rejected_and_output_limit_can_be_scored(self):
        self.config(lowConfidencePercent=0,degradedPercent=100,autoDisable=True,autoMoveGroup=True,targetGroupId='group-degraded')
        original=self.host.callback
        for terminal in ['response.failed','response.incomplete']:
            with self.subTest(terminal=terminal):
                identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':terminal})['submitted'][0]
                def callback(method,p,body):
                    if method=='host.model.stream_read':
                        return model_events({'type':'response.output_text.delta','delta':'12,34,56,'*80},
                                            {'type':terminal,'response':{'incomplete_details':{'reason':'max_output_tokens'}}},
                                            wire_kind='web_socket',end=True)
                    return original(method,p,body)
                self.host.callback=callback;self.host.tick()
                report=self.host.request('api/report?id='+identity)
                if terminal=='response.failed':
                    self.assertIsNotNone(report['attempts'][0]['error']);self.assertEqual(report['rounds'],[])
                    self.assertGreater(report['attempts'][0]['diagnostics']['outputBytes'],0)
                    self.assertGreater(report['attempts'][0]['diagnostics']['receivedBytes'],0)
                    self.assertEqual(self.host.state[('jobs',identity)]['value']['samples'],[])
                    self.assertEqual(self.host.disable_calls+self.host.move_calls,0)
                    self.host.request('api/cancel',{'id':identity})
                else:
                    self.assertEqual(report['status'],'completed');self.assertIsNone(report['attempts'][0]['error'])
                    self.assertEqual(report['attempts'][0]['diagnostics']['kind'],'output_limit')
                    self.assertTrue(report['attempts'][0]['diagnostics']['partial'])

    def test_audio_unsupported_requires_confirmation_and_preserves_fingerprint_settings(self):
        self.config(detectionMethod='audio',confirmationRounds=2,requestModel='my-fingerprint',
                    challengesPerRound=3,temperature=0.7,autoMoveGroup=True,targetGroupId='group-degraded',
                    requestRejectedAction='disable')
        identity=self.submit()
        self.config(detectionMethod='fingerprint')
        original=self.host.callback
        rejection={'error':{'message':'Audio input is not supported by this model.',
                            'code':'invalid_value','param':'input','type':'invalid_request_error'}}
        def callback(method,p,body):
            if method=='host.model.stream_read':
                if len(self.host.executions)==1:
                    raise SimulatedFault('Invalid upstream request.',http_status=400,details={
                        'kind':'invalid_request','provider':{'code':'invalid_value',
                        'raw_upstream_error':json.dumps(rejection),'request_id':'secret-do-not-display'}})
                return model_events({'type':'response.failed','response':rejection},wire_kind='web_socket',end=True)
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick()
        first=self.host.request('api/report?id='+identity)
        self.assertEqual(first['verdict'],'suspected')
        self.assertEqual(self.host.move_calls+self.host.disable_calls,0)
        self.host.tick(2)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['verdict'],'degraded')
        self.assertEqual([r['audio'] for r in report['rounds']],['unsupported','unsupported'])
        self.assertTrue(all(a['error'] is None for a in report['attempts']))
        self.assertEqual(self.host.move_calls,1)
        self.assertEqual(self.host.disable_calls,0)
        self.assertNotIn('secret-do-not-display',json.dumps(report))
        self.assertEqual(len(self.host.executions),2)
        self.assertIsNone(report['bankHash'])
        self.assertEqual(report['config']['requestModel'],'gpt-6.3-astra')
        self.assertEqual(self.host.request('api/bootstrap')['config']['requestModel'],'my-fingerprint')
        for params,body in self.host.executions:
            self.assertEqual(params['model'],'gpt-6.3-astra')
            self.assertEqual(params['account_id'],'acct-test')
            self.assertFalse({'reasoning','temperature','max_output_tokens'} & body.keys())
            part=body['input'][0]['content'][0]
            self.assertEqual(part['type'],'input_audio')
            prefix='data:audio/wav;base64,'
            self.assertTrue(part['audio_url'].startswith(prefix))
            wav=base64.b64decode(part['audio_url'][len(prefix):],validate=True)
            self.assertEqual(wav,(ROOT/'demo.wav').read_bytes())
            with wave.open(io.BytesIO(wav)) as clip:
                self.assertEqual(clip.getparams()[:4],(1,1,8000,80))

    def test_audio_retry_uses_demo_wav(self):
        self.config(detectionMethod='audio',failureRetries=1)
        identity=self.submit()
        original=self.host.callback
        def callback(method,p,body):
            if method!='host.model.stream_read':return original(method,p,body)
            if len(self.host.executions)==1:
                return model_events({'type':'response.output_text.delta','delta':'AUDIO'},end=True)
            return model_events({'type':'response.completed','response':{'output':[
                {'content':[{'type':'output_text','text':'AUDIO'}]}]}},end=True)
        self.host.callback=callback
        self.host.tick(2)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['verdict'],'no_match')
        self.assertNotIn('audioProbe',report['config'])
        self.assertNotIn('base64',json.dumps(report))
        self.assertEqual(len(self.host.executions),2)
        for _,body in self.host.executions:
            uri=body['input'][0]['content'][0]['audio_url']
            self.assertEqual(base64.b64decode(uri.split(',',1)[1]),(ROOT/'demo.wav').read_bytes())

    def test_audio_legacy_config_removes_custom_clip(self):
        cfg=self.config(detectionMethod='audio')
        plan=self.plan('old','group-test',detectionMethod='audio',audioProbe={'durationMs':750})
        data=dict(cfg,audioProbe={'frequencyHz':750},schedules=[plan])
        preview=self.host.request('api/config/preview',{'config':data})
        self.assertNotIn('audioProbe',json.dumps(preview))
        self.assertFalse(self.host.executions)

    def test_audio_short_success_and_unrelated_errors(self):
        self.config(detectionMethod='audio',failureRetries=1,autoDisable=True,autoMoveGroup=True,
                    targetGroupId='group-degraded',requestRejectedAction='disable')
        original=self.host.callback
        for case,signal in [('short','too_short'),('binary','too_short'),('accepted','accepted'),('timeout',None),
                            ('partial',None),('partial_none',None),('invalid_terminal',None),('other',None),('invalid',None),('denied',None)]:
            with self.subTest(case=case):
                def callback(method,p,body):
                    if method!='host.model.stream_read':return original(method,p,body)
                    if case=='binary':
                        # Large error details must be in the payload, outside the 64 KiB header.
                        raise SimulatedFault('Upstream request failed',http_status=400,details={'padding':'x'*65536},response={
                            'status':400,'content_type':b'application/json','headers':[('x-test',b'\xff')],
                            'body':raw({'error':{'code':'audio_too_short'},'private':'secret-do-not-display'})})
                    if case=='short':
                        return model_events({'type':'error','error':{'code':'audio_too_short'}},end=True)
                    if case=='accepted':
                        return model_events({'type':'response.completed','response':{'output':[
                            {'content':[{'type':'output_text','text':'AUDIO'}]}]}},end=True)
                    if case in ('partial','partial_none'):
                        return model_events({'type':'response.output_text.delta','delta':'AUDIO' if case=='partial' else 'NONE'},end=True)
                    if case=='invalid_terminal':
                        return model_events({'type':'response.completed','response':{'status':'incomplete','output':[
                            {'content':[{'type':'output_text','text':'NONE'}]}]}},end=True)
                    if case=='other':
                        return model_events({'type':'response.completed','response':{'output':[
                            {'content':[{'type':'output_text','text':'NONE of the above'}]}]}},end=True)
                    if case=='invalid':
                        return model_events({'type':'error','error':{'code':'invalid_value',
                            'message':'Unsupported audio format. File too short.'}},end=True)
                    if case=='denied':
                        raise SimulatedFault('Model unavailable',http_status=400,details={'provider':{'code':'model_not_found'}})
                    raise SimulatedFault('timeout')
                self.host.callback=callback
                if not signal:self.config(requestRejectedAction='continue')
                identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':case})['submitted'][0]
                self.host.tick(2)
                report=self.host.request('api/report?id='+identity)
                self.assertEqual(self.host.disable_calls+self.host.move_calls,0)
                self.assertNotIn('secret-do-not-display',json.dumps(report))
                if signal:
                    self.assertEqual(report['verdict'],'no_match')
                    self.assertEqual(report['rounds'][0]['audio'],signal)
                    self.assertIsNone(report['rounds'][0]['score'])
                    self.assertEqual(len(report['attempts']),1)
                    self.assertIsNone(report['attempts'][0]['error'])
                else:
                    self.assertEqual(report['status'],'failed')
                    self.assertEqual(report['rounds'],[])
                    self.assertEqual(len(report['attempts']),2)

    def test_completed_audio_none_confirms_degraded(self):
        self.config(detectionMethod='audio',failureRetries=2,autoDisable=True,autoMoveGroup=True,
                    targetGroupId='group-degraded',requestRejectedAction='disable')
        original=self.host.callback
        def callback(method,p,body):
            if method!='host.model.stream_read':return original(method,p,body)
            return model_events({'type':'response.created','response':{'top_p':0.98}},
                                {'type':'response.output_text.delta','delta':'NONE'},
                                {'type':'response.output_text.done','text':'NONE'},
                                {'type':'response.completed','response':{'status':'completed','output':[
                                    {'type':'message','content':[{'type':'output_text','text':'NONE'}]}]}},
                                wire_kind='web_socket',parsed=False,end=True)
        self.host.callback=callback
        identity=self.submit()
        self.host.tick(3)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual((report['status'],report['verdict']),('completed','degraded'))
        self.assertEqual(len(self.host.executions),1)
        self.assertEqual((self.host.disable_calls,self.host.move_calls),(1,1))
        self.assertEqual(report['rounds'][0]['audio'],'not_detected')
        self.assertEqual(report['rounds'][0]['topP'],0.98)
        self.assertIsNone(report['attempts'][0]['error'])
        self.assertEqual(report['attempts'][0]['diagnostics']['outputBytes'],4)
        revision=self.host.request('api/bootstrap')['configRevision']
        self.host.request('api/banks/downgrade',{'confirm':'2.2.1','revision':revision})
        legacy=self.host.request('api/report?id='+identity)
        self.assertNotIn('audioProbe',legacy['config'])
        self.assertNotIn('not_detected',json.dumps(legacy))

    def test_audio_none_ordered_and_independent_confirmation(self):
        self.config(detectionMethods=['audio','fingerprint'],confirmationMethod='audio',
                    requestModel='custom-fingerprint',autoMoveGroup=True,targetGroupId='group-degraded')
        original=self.host.callback
        for answer, verdict in [('AUDIO','inconclusive'),(' none ','degraded')]:
            offset=len(self.host.executions)
            def callback(method,p,body):
                if method!='host.model.stream_read' or len(self.host.executions)-offset==2:
                    return original(method,p,body)
                self.assertEqual(self.host.move_calls,0)
                value='NONE' if len(self.host.executions)-offset==1 else answer
                return model_events({'type':'response.output_text.delta','delta':value},
                                    {'type':'response.completed','response':{'output':[]}},end=True)
            self.host.callback=callback
            identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':verdict})['submitted'][0]
            self.host.tick(4)
            report=self.host.request('api/report?id='+identity)
            self.assertEqual(report['verdict'],verdict)
            self.assertEqual([r['method'] for r in report['methodResults']],['audio','fingerprint','audio'])
            params,body=self.host.executions[offset+1]
            self.assertEqual((params['model'],body['model']),('custom-fingerprint','custom-fingerprint'))
            self.assertTrue(report['methodResults'][-1]['confirmation'])
            self.assertEqual(self.host.move_calls,int(verdict=='degraded'))
            for _,body in self.host.executions[offset::2]:
                uri=body['input'][0]['content'][0]['audio_url']
                self.assertEqual(base64.b64decode(uri.split(',',1)[1]),(ROOT/'demo.wav').read_bytes())

    def test_fingerprint_only_as_confirmation_uses_submitted_model(self):
        self.config(detectionMethod='top_p',confirmationMethod='fingerprint',
                    requestModel='custom-sol',aliases={'custom-sol':'gpt-6.2-sol'},
                    degradeRule='target_mismatch',timeoutSeconds=6)
        identity=self.submit()
        self.config(requestModel='gpt-5.6-luna')
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read' and len(self.host.executions)==1:
                return model_events({'type':'response.completed','response':{'top_p':0.98}},end=True)
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick()
        self.assertEqual([(p['model'],body['model']) for p,body in self.host.executions],
                         [('gpt-6.3-astra','gpt-6.3-astra'),('custom-sol','custom-sol')])
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['config']['requestModel'],'custom-sol')
        self.assertTrue(report['rounds'][-1]['confirmation'])

    def test_top_p_ordered_detection_and_independent_confirmation(self):
        self.config(detectionMethods=['top_p','audio'],confirmationMethod='top_p',timeoutSeconds=5,
                    autoMoveGroup=True,targetGroupId='group-degraded')
        original=self.host.callback
        for initial, confirmation, verdict in [(0.98,1.0,'inconclusive'),(1.0,None,'no_match'),
                                                (0.98,0.98,'degraded')]:
            with self.subTest(initial=initial,confirmation=confirmation):
                offset=len(self.host.executions)
                def callback(method,p,body):
                    if method!='host.model.stream_read':return original(method,p,body)
                    request=len(self.host.executions)-offset
                    self.assertEqual(self.host.move_calls,0)
                    if request==2:
                        return model_events({'type':'error','error':{'code':'audio_too_short'}},end=True)
                    top_p=initial if request==1 else confirmation
                    return model_events({'type':'response.created','response':{'top_p':1.0}},
                                        {'type':'response.completed','response':{'top_p':top_p}},
                                        wire_kind='web_socket',parsed=False,end=True)
                self.host.callback=callback
                request_id=f'ordered-{initial}-{confirmation}'
                identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':request_id})['submitted'][0]
                self.host.tick()
                report=self.host.request('api/report?id='+identity)
                order=['top_p','audio']+(['top_p'] if confirmation is not None else [])
                self.assertEqual(report['verdict'],verdict)
                self.assertEqual([item['method'] for item in report['methodResults']],order)
                self.assertEqual([item['method'] for item in report['rounds']],order)
                self.assertEqual(report['rounds'][0]['topP'],initial)
                if confirmation is not None:
                    self.assertTrue(report['methodResults'][-1]['confirmation'])
                    self.assertEqual(report['rounds'][-1]['topP'],confirmation)
                self.assertEqual(self.host.move_calls,int(verdict=='degraded'))
                for index,(params,body) in enumerate(self.host.executions[offset:]):
                    self.assertEqual(params['model'],'gpt-6.3-astra')
                    self.assertNotIn('top_p',body)
                    if index!=1:
                        self.assertEqual(body['reasoning'],{'effort':'low'})
                        self.assertNotIn('temperature',body)
                        self.assertNotIn('max_output_tokens',body)
                        self.assertEqual(body['input'][0]['content'],[{'type':'input_text','text':'Reply with only OK.'}])
                    self.assertEqual(body['input'][0]['content'][0]['type'],'input_audio' if index==1 else 'input_text')
        bootstrap=self.host.request('api/bootstrap')
        self.host.request('api/banks/downgrade',{'confirm':'2.2.1','revision':bootstrap['configRevision']})
        saved=self.host.request('api/bootstrap')['config']
        self.assertEqual(saved['detectionMethod'],'audio')
        self.assertNotIn('detectionMethods',saved)
        self.assertNotIn('confirmationMethod',saved)
        snapshot=self.host.request('api/report?id='+identity)['config']
        self.assertEqual(snapshot['detectionMethod'],'audio')
        self.assertNotIn('detectionMethods',snapshot)
        self.assertNotIn('confirmationMethod',snapshot)

    def test_top_p_uses_created_fallback_and_preserves_unknown(self):
        self.config(detectionMethod='top_p',autoDisable=True)
        original=self.host.callback
        for created,response,verdict in [(None,{},'inconclusive'),
                                         (None,{'top_p':0.95},'inconclusive'),
                                         (1.0,{},'no_match')]:
            def callback(method,p,body):
                if method=='host.model.stream_read':
                    events=[] if created is None else [{'type':'response.created','response':{'top_p':created}}]
                    return model_events(*events,{'type':'response.completed','response':response},end=True)
                return original(method,p,body)
            self.host.callback=callback
            identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':f'{created}-{response}'})['submitted'][0]
            self.host.tick()
            report=self.host.request('api/report?id='+identity)
            self.assertEqual(report['verdict'],verdict)
            self.assertEqual(report['rounds'][0].get('topP'),response.get('top_p',created))
            self.assertEqual(len(report['attempts']),1)
            self.assertEqual(self.host.disable_calls,0)

    def passive_sample(self,req,top=0.98,transport='websocket',model='gpt-6.3-astra',
                       headers=None,explicit=False,outcome='succeeded',account='acct-test',status=200,skip=False,
                       completed_operation='generate',account_relation='unknown',credit=256*1024,split=None):
        # Run the actual SDK continuation and stream with source facts and credit.
        request={'model':'client-alias','input':'PRIVATE_PROMPT'}
        if explicit: request['top_p']=0.98
        if split:
            request['input']=''
            offset=raw(request).index(split)
            request['input']='x'*(self.host.chunk_bytes-offset-2)
            boundary=self.host.chunk_bytes
            self.assertEqual(raw(request)[boundary-2:boundary-2+len(split)],split)
        elif self.host.chunk_bytes:
            request['input']='x'*1048576
        head=dict(settings_sources={},request_id=req,client_key_id='key-test',account_group_ids=[],
                  mount='attempt',attempt_index=1,operation='generate',protocol='openai',endpoint='/v1/responses',
                  transport='http_sse',provider='openai',model='client-alias',account_id=account,
                  account_relation=account_relation,headers=[])
        i=self.host.start_call('middleware.handle',head,raw(request),stage='attempt')
        meta,data,body=self.host.receive()
        self.assertEqual(meta.get('method'),'host.middleware.next',meta)
        self.assertEqual((data['body'],data['header_mutations'],body),('preserve',[],b''))
        metadata=dict(provider='openai',upstream_model=model,provider_account_id=account,transport='websocket')
        self.host.send({'type':'result','id':meta['id']},dict(response=req,protocol='openai',status=200,metadata=metadata,
                       headers=[],body=dict(handle='body',framing='sse_event')))
        self.host.send({'type':'credit','id':i,'bytes':credit,'frames':32})
        meta,data,body=self.host.receive()
        self.assertEqual(meta['type'],'result',meta)
        self.assertEqual(data['header_mutations'],[])
        if skip:
            self.assertEqual(data['body']['kind'],'pass_through')
            self.assertEqual(self.host.receive()[0]['type'],'end')
            return
        self.assertEqual(data['body']['kind'],'stream')
        frames=[b'data: '+raw(dict(type='response.created',response=dict(top_p=top,model='response-alias')))+b'\n\n',
                b'data: '+raw(dict(type='response.completed',response=dict(top_p=1,output='PRIVATE_OUTPUT')))+b'\n\n']
        sequence=0
        for n,frame in enumerate(frames,1):
            meta,data,_=self.host.receive()
            self.assertEqual(meta['method'],'host.middleware.body_read')
            self.host.send({'type':'result','id':meta['id']},dict(framing='sse_event',source_id=n,terminal=n==2,eof=False),frame)
            meta,data,_=self.host.receive()
            self.assertEqual(meta['method'],'host.middleware.body_facts')
            obs=dict(transport=transport,status_code=status,client_headers=[dict(name=k,value=header_value(v)) for k,v in (headers or {}).items()])
            event=raw(dict(host=dict(middleware_transformed=False,observation=obs)))
            self.host.send({'type':'result','id':meta['id']},{'present':True},b'GPE2'+struct.pack('>III',len(event),0,0)+event)
            body=bytearray()
            while True:
                meta,_,chunk=self.host.receive()
                self.assertEqual((meta['type'],meta['id'],meta['sequence']),('stream',i,sequence))
                self.assertLessEqual(len(chunk),credit)
                sequence+=1
                body.extend(chunk)
                self.host.send({'type':'credit','id':i,'bytes':len(chunk),'frames':1})
                if not meta['more']:break
            self.assertEqual(body,b'GMB1'+bytes([1])+struct.pack('>Q',n)+bytes([0])+frame)
        meta,data,_=self.host.receive()
        self.assertEqual(meta['method'],'host.middleware.body_read')
        self.host.send({'type':'result','id':meta['id']},dict(framing='sse_event',source_id=0,terminal=False,eof=True))
        self.assertEqual(self.host.receive()[0]['type'],'end')
        event=dict(event_id=req,request_id=req,config_revision=1,operation=completed_operation,provider='openai',
                   account_id=account,upstream_model=model,completed_at_ms=int(time.time()*1000),
                   terminal=dict(outcome=outcome,send_state='sent',attempt_count=1,client_status_code=200),usage={})
        for _ in range(2):
            self.host.call('observer.observe',dict(event='request_completed',data=event),stage='observation',timeout_ms=1000)
        return self.host.request('api/passive')['accounts']

    def test_chunked_call_interleaves_scheduler_and_cancellation(self):
        h=Host(call_chunk_bytes=131072)
        self.addCleanup(h.close)
        h.hold_continuations=True
        call=h.start_call('management.handle',dict(method='POST',path='api/config/preview',query='',
                          content_type='application/json',headers=[]),b' '*1048576)
        decision=h.call('policy.schedule_account',dict(request_id='small',attempt_index=1,
                        provider='openai',model='test',candidates=[]),stage='scheduling',timeout_ms=1000)
        self.assertEqual(decision,({'decision':'delegate','rules':[]},b''))
        h.send({'type':'cancel','id':call})
        meta,_,_=h.receive()
        self.assertEqual((meta['type'],meta['id']),('cancelled',call))

    def test_chunked_call_top_p_on_both_transports(self):
        self.host=Host(call_chunk_bytes=131072)
        self.addCleanup(self.host.close)
        rule=dict(model='custom-model',safety='off',httpTopP=0.98,wsTopP=0.98)
        self.config(triggerErrorCodes=[],passive=dict(enabled=True,rules=[rule]))
        for transport in ['http_sse','websocket']:
            for token in [b'top_p',b'0.98']:
                got=self.passive_sample(transport+token.decode(),model='custom-model',transport=transport,
                                        explicit=True,split=token,credit=32)
                self.assertEqual(got,[])
        # The simulated completed always carries 1.0. The first created wins.
        for transport in ['http_sse','websocket']:
            for top in [0.98,1.0]:
                got=self.passive_sample(transport+str(top),top=top,model='custom-model',transport=transport,credit=32)
                self.assertEqual(got[0]['matched'],top==0.98)

    def test_rpc_v9_fragmented_passive_stream(self):
        self.config(triggerErrorCodes=[],passive=dict(enabled=True))
        accounts=self.passive_sample('fragmented',credit=32)
        self.assertEqual(len(accounts),1)

    def passive_schedule(self, model='gpt-6.3-astra', role='ordinary'):
        candidate=dict(account_id='acct-test',role=role,session_bound=True,available=True,weight=1,in_flight=0,maximum_concurrency=4)
        return self.host.call('policy.schedule_account',dict(request_id='next',attempt_index=1,provider='openai',
                              model=model,candidates=[candidate]),stage='scheduling',timeout_ms=1000)[0]

    def test_passive_hit_only_queues_active_recheck_and_shares_cooldown(self):
        self.config(triggerErrorCodes=[],passive=dict(enabled=True),moveBeforeDetection=False,pendingGroupId='group-degraded')
        sample=self.passive_sample
        for r,options in [('failed',dict(outcome='failed')),('bad',dict(status=429)),('explicit',dict(explicit=True)),
                          ('sol',dict(model='gpt-6.2-sol'))]:
            self.assertFalse(sample(r,**options))
        a=sample('first')[0]
        self.assertTrue(a['matched'])
        self.assertEqual(a['signals']['responseModel'],'response-alias')
        self.assertFalse({'degraded','lastDegraded','restricted','consecutive'} & a.keys())
        self.assertFalse(sample('next',1.0)[0]['matched'])
        self.assertEqual(self.passive_schedule(),{'decision':'delegate','rules':[]})
        self.assertFalse(self.host.executions or self.host.updates)
        self.host.tick(2)
        jobs=self.host.request('api/jobs')['jobs']
        self.assertEqual(len(jobs),1)
        self.assertEqual(jobs[0]['source'],'passive')
        report=self.host.request('api/report?id='+jobs[0]['id'])
        self.assertEqual(report['trigger']['requestId'],'first')
        self.assertIn('gpt-6.3-astra',report['trigger']['message'])
        self.assertFalse(report['config'].get('moveBeforeDetection'))
        self.assertFalse(self.host.updates)
        self.assertEqual(len(self.host.executions),1)
        self.assertNotIn('PRIVATE_',str(self.host.state))
        self.config(triggerErrorCodes=[503])
        self.error_log('overlap',upstreamStatusCode=503)
        sample('another')
        self.host.tick()
        self.assertEqual(len(self.host.executions),1)
        self.assertEqual(self.passive_schedule(),{'decision':'delegate','rules':[]})
        self.host.close()
        self.host=Host(state=self.host.state);self.addCleanup(self.host.close)
        self.host.tick()
        self.assertFalse(self.host.executions)
        self.assertEqual(self.host.request('api/passive')['accounts'][0]['requestId'],'another')

    def test_passive_http_facts_and_priority(self):
        self.config(triggerErrorCodes=[],passive={'enabled':True})
        def sample(req,**kwargs):return self.passive_sample(req,transport='http_sse',**kwargs)[0]
        a=sample('yes',headers={'X-Codex-Safety-Buffering-Enabled':' YES '})
        self.assertFalse(a['matched'])
        self.assertEqual(sample('conflict',top=1.0,headers={'cf-ray':'redacted'}),a)
        b=sample('no',top=1.0,headers={'x-codex-safety-buffering-enabled':'0'})
        self.assertTrue(b['matched'])
        self.assertIn('缺失',sample('combined',headers={'request-id':'r'})['reason'])
        self.assertFalse(self.host.executions or self.host.updates)
        self.host.tick(2)
        self.assertEqual(len(self.host.executions),1)

    def test_passive_scope_and_recheck_current_membership(self):
        scope=dict(enabled=True,plans=['team','PLUS'],groups=['group-test','__ungrouped__'])
        self.config(triggerErrorCodes=[],triggerPlans=['free'],triggerGroups=['group-degraded'],passive=scope)
        self.assertTrue(self.passive_sample('inside')[0]['matched'])
        self.host.memberships=['group-degraded']
        self.host.tick()
        self.assertFalse(self.host.executions)
        self.assertFalse(self.host.request('api/passive')['accounts'][0]['inScope'])
        self.passive_sample('outside',skip=True)
        self.host.memberships=[]
        self.host.tick()
        self.config(passive=dict(scope,plans=['team']))
        self.passive_sample('wrong-plan',skip=True)
        self.config(passive=scope)
        self.assertTrue(self.passive_sample('ungrouped')[0]['matched'])
        self.host.tick(2)
        self.assertEqual(len(self.host.executions),1)

    def test_late_passive_lookup_failure_preserves_newer_scope(self):
        self.config(triggerErrorCodes=[],passive=dict(enabled=True,groups=['group-test']))
        self.passive_sample('inside')
        self.host.memberships=['group-degraded']
        self.assertFalse(self.host.request('api/passive')['accounts'][0]['inScope'])
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.http.dispatch' and p['uri'].startswith('/api/admin/accounts?'):
                self.host.callback=original
                self.host.memberships=['group-test']
                newer=self.host.request('api/passive')
                self.assertFalse(newer['scopePending'])
                self.assertTrue(newer['accounts'][0]['inScope'])
                raise SimulatedFault('older account lookup failed')
            return original(method,p,body)
        self.host.call_budgets['management']=6000
        self.host.callback=callback
        # Inspect the late reply itself. A fresh GET would start another lookup.
        late=self.host.request('api/passive')
        self.assertFalse(late['scopePending'])
        self.assertTrue(late['accounts'][0]['inScope'])

    def test_passive_retries_account_lookup_without_expanding_scope(self):
        self.config(triggerErrorCodes=[],passive=dict(enabled=True,plans=['plus']))
        self.passive_sample('before-outage')
        callback=self.host.callback
        def outage(method,p,body):
            if method=='host.http.dispatch' and p['uri'].startswith('/api/admin/accounts?'):
                raise SimulatedFault('account list unavailable')
            return callback(method,p,body)
        self.host.callback=outage
        self.host.tick()
        self.assertTrue(self.host.request('api/passive')['scopePending'])
        self.passive_sample('during-outage',skip=True)
        self.assertFalse(self.host.executions)
        self.host.callback=callback
        self.host.tick(2)
        jobs=self.host.request('api/jobs')['jobs']
        self.assertEqual(len(jobs),1)
        report=self.host.request('api/report?id='+jobs[0]['id'])
        self.assertEqual(report['trigger']['requestId'],'before-outage')

    def test_passive_respects_log_cooldown(self):
        self.config(triggerErrorCodes=[503],passive=dict(enabled=True))
        self.error_log('log-first',upstreamStatusCode=503)
        self.host.tick(2)
        self.assertTrue(self.passive_sample('after-log')[0]['matched'])
        self.host.tick()
        jobs=self.host.request('api/jobs')['jobs']
        self.assertEqual([job['source'] for job in jobs],['error_code'])

    def test_passive_per_model_http_and_ws(self):
        rule=dict(model='custom-model',safety='disabled',httpTopP=0.97,wsTopP=0.93)
        self.config(triggerErrorCodes=[],passive=dict(enabled=True,rules=[rule]))
        self.passive_sample('chosen',explicit=True,skip=True)
        self.host.tick()
        self.assertFalse(self.host.executions)
        def sample(req,value,transport='websocket',**kwargs):
            return self.passive_sample(req,value,model='openai/CUSTOM-MODEL-fast:test',transport=transport,**kwargs)[0]
        self.assertFalse(sample('ws-no',0.97)['matched'])
        self.assertFalse(sample('http-no',0.93,'http_sse')['matched'])
        self.assertTrue(sample('ws',0.93)['matched'])
        self.assertTrue(sample('http',0.97,'http_sse')['matched'])
        self.config(passive=dict(enabled=False))
        self.host.tick()
        self.assertFalse(self.host.executions)

    def assert_passive_pass_through(self,operation,endpoint,transport,model,session='business'):
        head=dict(settings_sources={},request_id=operation,client_key_id='key-test',account_group_ids=[],
                  mount='attempt',attempt_index=1,operation=operation,protocol='openai',endpoint=endpoint,
                  transport=transport,provider='openai',model=model,account_id='acct-test',account_relation='unknown',
                  headers=[dict(name='session-id',value=header_value(session))])
        i=self.host.start_call('middleware.handle',head,raw({'model':model}),stage='attempt')
        meta,data,body=self.host.receive()
        self.assertEqual(meta.get('method'),'host.middleware.next')
        self.assertEqual((data['body'],data['header_mutations'],body),('preserve',[],b''))
        headers=[dict(name=k,value=header_value('test')) for k in ('cf-ray','x-oai-request-id')]
        framing='json_document' if transport=='http_json' else 'sse_event'
        self.host.send({'type':'result','id':meta['id']},dict(response=operation,protocol='openai',status=200,
                       headers=headers,body=dict(handle='body',framing=framing)))
        self.host.send({'type':'credit','id':i,'bytes':1024,'frames':1})
        response,_=self.host.finish_call(i,'middleware.handle')
        self.assertEqual(response['body']['kind'],'pass_through',operation)
        self.assertEqual(self.host.receive()[0]['type'],'end')

    def test_passive_skips_non_generation_operations(self):
        self.config(triggerErrorCodes=[],passive=dict(enabled=True))
        previous=self.passive_sample('normal',top=1.0)
        self.assertFalse(previous[0]['matched'])
        for operation in ('search','count_tokens','generate_image','provider_http','query'):
            endpoint='/v1/alpha/search' if operation=='search' else '/v1/responses'
            self.assert_passive_pass_through(operation,endpoint,'http_json','gpt-6.3-astra')
        self.assertEqual(self.host.request('api/passive')['accounts'],previous)
        self.host.tick(2)
        self.assertFalse(self.host.request('api/jobs')['jobs'] or self.host.executions)

    def test_passive_rejects_non_generation_completion(self):
        self.config(triggerErrorCodes=[],passive=dict(enabled=True))
        self.assertFalse(self.passive_sample('mismatch',completed_operation='search'))
        self.host.tick(2)
        self.assertFalse(self.host.request('api/jobs')['jobs'] or self.host.executions)

    def test_passive_counts_valid_observations_per_account(self):
        self.config(triggerErrorCodes=[],passive=dict(enabled=True))
        def counts():
            return {a['accountId']:(a['normalCount'],a['abnormalCount'])
                    for a in self.host.request('api/passive')['accounts']}
        # passive_sample delivers each completion twice.
        self.passive_sample('normal',top=1.0)
        self.passive_sample('failed',outcome='failed')
        self.passive_sample('ignored',explicit=True)
        self.passive_sample('hit',transport='http_sse',headers={'cf-ray':'test'})
        self.passive_sample('hit-again',account_relation='same')
        self.passive_sample('other',account='acct-other',account_relation='different',top=1.0)
        expected={'acct-test':(1,2),'acct-other':(1,0)}
        self.assertEqual(counts(),expected)
        self.host.tick(2)
        self.host.close()
        self.host=Host(state=self.host.state);self.addCleanup(self.host.close)
        self.assertEqual(counts(),expected)
        self.host.request('api/passive/reset',dict(accountId='acct-test',requestId='hit-again'))
        self.passive_sample('new')
        self.assertEqual(counts(),{'acct-test':(0,1),'acct-other':(1,0)})

    def test_passive_disabled_internal_and_unsupported_models_pass_through(self):
        for enabled,model,transport,session in [(False,'gpt-6.3-astra','http_sse','business'),
                 (True,'gpt-6.3-astra','internal','business'),(True,'gpt-6.3-astra','http_sse','audio-probe-1'),
                 (True,'gpt-6.3-astra-mini','http_sse','business')]:
            self.config(passive=dict(enabled=enabled),triggerErrorCodes=[])
            self.assert_passive_pass_through('generate','responses',transport,model,session)
        self.assertFalse(self.host.request('api/passive')['accounts'])

    def test_passive_reset_storage_failure_preserves_observation(self):
        self.config(triggerErrorCodes=[],passive=dict(enabled=True))
        self.passive_sample('hit')
        self.host.tick()
        self.host.fail_put=lambda key,value:key[0]=='passive'
        self.host.request('api/passive/reset',dict(accountId='acct-test',requestId='hit'),ok=False)
        self.assertEqual(self.host.request('api/passive')['accounts'][0]['requestId'],'hit')
        self.host.fail_put=None
        self.host.request('api/passive/reset',dict(accountId='acct-test',requestId='hit'))
        self.assertFalse(self.host.request('api/passive')['accounts'])

    def test_active_top_p_survives_preview_and_restart_alongside_passive_rules(self):
        plan=self.plan('all','group-test')
        self.config(detectionMethod='top_p',confirmationRounds=2,passive=dict(enabled=True),schedules=[plan])
        saved=self.host.request('api/bootstrap')['config']
        self.assertEqual(self.host.request('api/config/preview',{'config':saved})['config'],saved)
        identity=self.submit()
        self.host.close()
        self.host=Host(state=self.host.state)
        self.addCleanup(self.host.close)
        self.assertEqual(self.host.request('api/bootstrap')['config'],saved)
        original=self.host.callback
        def callback(method,p,body):
            if method!='host.model.stream_read':return original(method,p,body)
            return model_events({'type':'response.completed','response':{'top_p':0.98 if len(self.host.executions)<=2 else 1}},end=True)
        self.host.callback=callback
        self.host.tick(2)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['verdict'],'degraded')
        self.assertEqual([r['topP'] for r in report['rounds']],[0.98,0.98])
        self.assertIsNone(report['bankHash'])
        self.assertTrue(self.passive_sample('business')[0]['matched'])
        self.host.tick(2)
        job=next(j for j in self.host.request('api/jobs')['jobs'] if j['source']=='passive')
        report=self.host.request('api/report?id='+job['id'])
        self.assertEqual(report['verdict'],'no_match')
        self.assertEqual(report['rounds'][0]['topP'],1)
        self.assertEqual(len(self.host.executions),3)

    def test_plan_top_p_confirmation_retries_failed_stream(self):
        plan=self.plan('check','group-test')
        self.config(schedules=[plan],detectionMethod='audio',confirmationMethod='top_p',
                    failureRetries=1,autoMoveGroup=True,targetGroupId='group-degraded')
        self.assertEqual(self.run_plan('check')['submitted'],1)
        original=self.host.callback
        def callback(method,p,body):
            if method!='host.model.stream_read':return original(method,p,body)
            self.assertEqual(self.host.move_calls,0)
            if len(self.host.executions)==1:
                return model_events({'type':'response.output_text.delta','delta':'NONE'},
                                    {'type':'response.completed','response':{'top_p':1}},end=True)
            if len(self.host.executions)==2:
                return model_events({'type':'response.created','response':{'top_p':1}},
                                    {'type':'response.failed','response':{'error':{'code':'server_error'}}},end=True)
            return model_events({'type':'response.completed','response':{'top_p':0.98}},end=True)
        self.host.callback=callback
        self.host.tick(3)
        job=self.host.request('api/jobs')['jobs'][0]
        report=self.host.request('api/report?id='+job['id'])
        self.assertEqual(report['verdict'],'degraded')
        self.assertEqual([a['diagnostics']['method'] for a in report['attempts']],['audio','top_p','top_p'])
        self.assertTrue(report['rounds'][-1]['confirmation'])
        self.assertEqual(self.host.move_calls,1)

    def test_top_p_requires_successful_completion(self):
        self.config(detectionMethod='top_p',failureRetries=0,autoDisable=True)
        original=self.host.callback
        endings=[
            [],
            [{'type':'response.incomplete','response':{'incomplete_details':{'reason':'max_output_tokens'}}}],
            [{'type':'response.completed','response':{'status':'failed','top_p':0.98}}],
        ]
        for i,terminal in enumerate(endings):
            def callback(method,p,body):
                if method!='host.model.stream_read':return original(method,p,body)
                return model_events({'type':'response.created','response':{'top_p':0.98}},*terminal,end=True)
            self.host.callback=callback
            identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':f'incomplete-{i}'})['submitted'][0]
            self.host.tick()
            report=self.host.request('api/report?id='+identity)
            self.assertEqual(report['status'],'failed')
            self.assertEqual(report['rounds'],[])
            self.assertEqual(self.host.disable_calls,0)

    def test_passive_migrates_saved_active_top_p_without_sending(self):
        self.config(triggerErrorCodes=[503],detectionMethod='audio')
        identity=self.submit()
        self.host.close()
        state=self.host.state
        old=state['control','main']['value']['config']
        old.pop('passive',None)
        old.update(detectionMethod='top_p',audioProbe={'durationMs':500})
        state['jobs',identity]['value']['config'].update(detectionMethod='top_p')
        self.host=Host(state=state)
        self.addCleanup(self.host.close)
        self.error_log('legacy',upstreamStatusCode=503)
        self.host.tick()
        cfg=self.host.request('api/bootstrap')['config']
        self.assertTrue(cfg['triggerPaused'])
        self.assertEqual(cfg['triggerErrorCodes'],[503])
        self.assertFalse(cfg['passive']['enabled'])
        self.assertEqual(cfg['passive']['rules'][0]['safety'],'off')
        self.assertNotIn('audioProbe',cfg)
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'interrupted')
        self.assertFalse(self.host.executions or self.host.updates)

    def test_passive_upgrade_keeps_history_without_restriction_or_replay(self):
        self.config(triggerErrorCodes=[])
        state=self.host.state
        self.host.close()
        state['control','main']['value']['config']['passive']=dict(enabled=True,mode='top_p',degradedThreshold=1,restrictOnDegraded=True)
        slot=dict(requestId='legacy',model='gpt-6.3-astra',at=1,reason='top_p_098',
                  signals=dict(websocket=True,trustedHttp=False,explicit=False,topP=0.98),
                  lastDegraded=True,degraded=True,restricted=True,consecutive=5)
        state['passive','slots-0']=dict(value={'acct-test':slot},version=1,schema_version=1)
        self.host=Host(state=state);self.addCleanup(self.host.close)
        self.assertEqual(self.passive_schedule(),{'decision':'delegate','rules':[]})
        passive=self.host.request('api/bootstrap')['config']['passive']
        self.assertFalse(passive['enabled'])
        self.assertEqual(passive['rules'][0]['safety'],'off')
        self.assertNotIn('mode',passive)
        a=self.host.request('api/passive')['accounts'][0]
        self.assertIsNone(a['matched'])
        self.assertEqual((a['normalCount'],a['abnormalCount']),(0,0))
        self.assertNotIn('restricted',a)
        self.config(passive=dict(passive,enabled=True))
        self.host.tick()
        self.assertFalse(self.host.executions or self.host.updates)
        self.assertEqual(self.passive_schedule(),{'decision':'delegate','rules':[]})

    def test_passive_uses_active_verdict_and_independent_queue(self):
        self.config(triggerErrorCodes=[503],moveBeforeDetection=False,pendingGroupId='group-degraded',
                    passive=dict(enabled=True),detectionMethod='audio',confirmationRounds=1)
        self.error_log('simultaneous',upstreamStatusCode=503)
        self.passive_sample('same-window')
        original=self.host.callback
        def callback(method,params,body):
            if method=='host.model.stream_read':
                self.assertFalse(self.host.updates)
                return model_events({'type':'response.output_text.delta','delta':'AUDIO'},
                                    {'type':'response.completed','response':{'output':[]}},end=True)
            return original(method,params,body)
        self.host.callback=callback
        self.host.tick(2)
        jobs=self.host.request('api/jobs')['jobs']
        self.assertEqual(len(jobs),1)
        self.assertEqual((jobs[0]['source'],jobs[0]['verdict']),('passive','no_match'))
        self.assertFalse(self.host.updates)
        self.host.callback=original
        self.config(triggerCooldownMinutes=0,triggerErrorCodes=[],detectionMethod='fingerprint',
                    lowConfidencePercent=100,degradedPercent=100,lowConfidenceRetries=5,retryDelaySeconds=3600)
        self.passive_sample('recheck')
        self.host.tick()
        def live():
            return [j for j in self.host.request('api/jobs')['jobs'] if j['status'] in ('queued','running')]
        self.assertEqual(len(live()),1)
        self.host.request('api/cancel',{'source':'error_code'})
        self.assertEqual(len(live()),1)
        self.host.request('api/cancel',{'source':'passive'})
        self.assertFalse(live())

    def test_passive_top_p_upgrade_and_validation(self):
        b=self.host.request('api/bootstrap')
        default=b['config']['passive']
        self.assertFalse(default['enabled'])
        self.assertEqual(len(default['rules']),4)
        for invalid in [dict(plans=[' ']),dict(groups=['bad id']),dict(rules=[dict(model='m',httpTopP=2)]),
                        dict(rules=[dict(model='m')]),dict(rules=[dict(model='m',wsTopP=1),dict(model='openai/M-fast',wsTopP=0)])]:
            self.host.request('api/config/preview',{'config':{'passive':invalid}},ok=False)
        legacy=dict(enabled=True,mode='combined',degradedThreshold=3,restrictOnDegraded=True)
        self.assertEqual(self.host.request('api/config/preview',{'config':{'passive':legacy}})['config']['passive'],default)
        self.host.request('api/config',{'config':{'detectionMethods':['top_p','top_p']},'revision':b['configRevision']},ok=False)
        old={'detectionMethods':['top_p','audio'],'confirmationMethod':'top_p','autoDisable':True,
             'schedules':[self.plan('old','group-test',detectionMethod='top_p')]}
        cfg=self.host.request('api/config/preview',{'config':old})['config']
        self.assertEqual(cfg['detectionMethod'],'audio')
        self.assertTrue(cfg['triggerPaused'])
        self.assertEqual(cfg['triggerErrorCodes'],['server_is_overloaded'])
        self.assertNotIn('confirmationMethod',cfg)
        self.assertFalse(cfg['autoDisable'] or cfg['schedules'][0]['schedule']['enabled'])
        self.assertFalse(cfg['passive']['enabled'])
        self.assertEqual(len(cfg['passive']['rules']),2)
        self.assertNotIn('detection',cfg['schedules'][0])

    def test_overload_details_reach_jobs_and_reports(self):
        self.config(failureRetries=0)
        original=self.host.callback
        message='Our servers are currently overloaded. Please try again later.'
        for source in ['rpc','websocket']:
            with self.subTest(source=source):
                def callback(method,p,body):
                    if method=='host.model.stream_read':
                        if source=='rpc':
                            raise SimulatedFault(message,code='upstream',http_status=503,details={
                                'kind':'upstream_unavailable','code':'upstream_unavailable',
                                'provider':{'code':'server_is_overloaded','retry_after_ms':360000,
                                            # CPR 3.66 stores max_retries in runtime settings.
                                            'pre_delivery_retry':{'kind':'same_account_transient_retry',
                                                'initial_delay_ms':500,'max_delay_ms':5000,'jitter_ms':100,
                                                'policy':'retry_then_rotate_account'},
                                            'raw_upstream_error':'secret-do-not-display'},
                            })
                        return model_events({'type':'error','error':{
                            'code':'server_is_overloaded','message':message,
                            'headers':{'retry-after':'360','authorization':'secret-do-not-display'},
                        }},wire_kind='web_socket',end=True)
                    return original(method,p,body)
                self.host.callback=callback
                identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':source})['submitted'][0]
                self.host.tick()
                job=self.host.request('api/jobs')['jobs'][0]
                report=self.host.request('api/report?id='+identity)
                for result in [job,report]:
                    self.assertEqual(result['status'],'failed')
                    self.assertEqual(result['message'],message)
                    self.assertNotIn('secret-do-not-display',json.dumps(result))
                self.assertEqual(job['failure'],{
                    'classification':'upstream_unavailable','code':'server_is_overloaded',
                    'retryAfterMs':360000,'httpStatus':503 if source=='rpc' else None,
                })
                self.assertEqual(report['attempts'][0]['diagnostics']['failure'],job['failure'])

    def test_overload_error_code_is_visible_while_waiting_for_retry(self):
        self.config(failureRetries=1,retryDelaySeconds=3600)
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                raise SimulatedFault('Upstream service is unavailable.',code='upstream',details={
                    'kind':'upstream_unavailable','code':'server_is_overloaded','retry_after_ms':360000,
                })
            return original(method,p,body)
        self.host.callback=callback
        identity=self.submit()
        self.host.tick()
        job=self.host.request('api/progress')['jobs'][0]
        self.assertEqual(job['progress']['stage'],'waiting_retry')
        self.assertEqual(job['failure']['code'],'server_is_overloaded')
        self.assertEqual(self.host.request('api/report?id='+identity)['attempts'][-1]['diagnostics']['failure'],job['failure'])
        state=self.host.state
        self.host.close()
        self.host=Host(state=state)
        self.addCleanup(self.host.close)
        self.assertEqual(self.host.request('api/jobs')['jobs'][0]['failure'],job['failure'])
        self.assertEqual(len(self.host.executions),0)

    def test_completed_result_survives_eof_drain_timeout(self):
        self.config(lowConfidencePercent=0,degradedPercent=100,timeoutSeconds=1)
        identity=self.submit();original=self.host.callback;reads=[]
        def callback(method,p,body):
            result,payload=original(method,p,body)
            if method=='host.model.stream_read':
                reads.append(True)
                if len(reads)>1:self.host.callback_response_delay=3
                result['end']=False
            return result,payload
        self.host.callback=callback;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed');self.assertFalse(report['attempts'][0]['diagnostics']['partial'])
        self.assertEqual(len(reads),2);self.assertEqual(self.host.closes,1)
        self.assertEqual(report['attempts'][0]['diagnostics']['kind'],'completed')

    def test_batch_continues_in_same_callback_after_confirmed_move(self):
        self.host.additional_accounts=[{'id':'acct-two','name':'second','provider':'openai','enabled':True,'status':'normal','planType':'plus','groups':[]}]
        self.confirmed_config(autoMoveGroup=True,targetGroupId='group-degraded')
        ids=self.host.request('api/submit',{'accountIds':['acct-test','acct-two'],'requestId':'continuous-batch'})['submitted']
        original=self.host.callback;order=[]
        def callback(method,p,body):
            # Parallel waves start peer probes before the first verdict's
            # account action finishes; both actions still complete inside
            # this callback before the reports are read.
            if method=='host.model.execute_stream':order.append(p['account_id'])
            return original(method,p,body)
        self.host.callback=callback;self.host.tick()
        self.assertEqual(len(self.host.executions),2)
        for identity in ids:
            report=self.host.request('api/report?id='+identity)
            self.assertEqual(report['verdict'],'degraded');self.assertEqual(report['groupState'],'moved')
        self.assertEqual(sorted(order),['acct-test','acct-two'])
        self.assertEqual(self.host.move_calls,1) # Mock memberships are shared, so the second move is already satisfied.

    def test_cancelled_maintenance_recovers_pending_probes(self):
        self.host.additional_accounts=[{'id':'acct-two','name':'second','provider':'openai','enabled':True,'status':'normal','groups':[]}]
        self.config(lowConfidencePercent=0,degradedPercent=100,maxConcurrency=2)
        ids=self.host.request('api/submit',{'accountIds':['acct-test','acct-two'],'requestId':'cancel-recovery'})['submitted']
        original=self.host.callback;delayed=False
        def callback(method,p,body):
            nonlocal delayed
            result=original(method,p,body)
            if (not delayed and method=='host.state.put' and p['namespace']=='jobs'
                    and p['value'].get('pendingProbe') and p['value'].get('accountId')=='acct-two'):
                delayed=True;self.host.callback_response_delay=8.5
            return result
        self.host.callback=callback
        with self.assertRaises(AssertionError) as cancelled:
            self.host.tick(budget_ms=8000)
        self.assertIn('timed out',str(cancelled.exception))
        before=len(self.host.executions)
        self.host.tick()
        for identity in ids:
            report=self.host.request('api/report?id='+identity)
            self.assertEqual(report['status'],'interrupted')
            self.assertFalse(report['pendingProbe'])
            self.assertIn('中断',report['message'])
        # An uncertain in-flight probe must not be silently resent.
        self.assertEqual(len(self.host.executions),before)

    def test_slow_move_defers_to_next_callback_without_duplicate_update(self):
        self.confirmed_config(autoMoveGroup=True,targetGroupId='group-degraded')
        identity=self.submit();original=self.host.callback
        def callback(method,p,body):
            result=original(method,p,body)
            if method=='host.http.dispatch' and '/accounts/batch-update' in p['uri']:
                self.host.callback_response_delay=20
            return result
        self.host.callback=callback;started=time.monotonic();self.host.tick(budget_ms=10000)
        report=self.host.request('api/report?id='+identity)
        self.assertLess(time.monotonic()-started,10)
        # The idempotent update completed host-side, but its response missed
        # this callback. Keep the action pending instead of reporting failure.
        self.assertEqual(report['groupState'],'pending');self.assertIsNone(report['groupError'])
        self.assertFalse(self.host.request('api/submit',dict(accountIds=['acct-test'],requestId='during-action'))['submitted'])
        self.assertEqual(self.host.move_calls,1)
        self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['groupState'],'moved')
        self.assertEqual(self.host.move_calls,1);self.assertEqual(len(self.host.executions),1)

    def test_dispatch_starts_without_maintenance_and_ignores_overlapping_dispatch(self):
        self.arm_due_schedule(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit()
        progress=self.host.request('api/progress')
        self.assertTrue(progress['dispatchReady'])
        self.assertEqual(self.host.executions,[])
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                self.assertFalse(self.host.request('api/progress')['dispatchReady'])
                self.host.request('api/dispatch',{})
            return original(method,p,body)
        self.host.callback=callback
        self.host.request('api/dispatch',{})
        self.host.request('api/dispatch',{})
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        self.assertEqual(len(self.host.executions),1)
        self.assertEqual(self.host.request('api/jobs')['nextDue'],1)
        self.assertFalse(self.host.error_log_queries)
        self.assertFalse(self.host.request('api/progress')['dispatchReady'])

    def test_dispatch_retries_after_delay_in_same_call(self):
        self.config(failureRetries=1,retryDelaySeconds=1,lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit()
        original=self.host.callback
        starts=[]
        def callback(method,p,body):
            if method=='host.model.execute_stream':
                starts.append(time.monotonic())
            if method=='host.model.stream_read' and len(starts)==1:
                raise SimulatedFault('upstream temporarily unavailable status=503')
            return original(method,p,body)
        self.host.callback=callback
        self.host.request('api/dispatch',{})
        self.assertEqual(len(starts),2)
        self.assertGreaterEqual(starts[1]-starts[0],0.99)
        self.assertLess(starts[1]-starts[0],4)
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        self.host.tick()
        self.assertEqual(len(starts),2)

    def test_maintenance_continues_challenges_and_zero_delay_retest_fairly(self):
        self.host.additional_accounts=[{'id':'acct-two','name':'second','provider':'openai','enabled':True,'status':'normal','groups':[]}]
        self.config(challengesPerRound=3,maxConcurrency=1,lowConfidencePercent=100,
                    degradedPercent=100,lowConfidenceRetries=1,retryDelaySeconds=0)
        ids=['acct-test','acct-two']
        self.host.request('api/submit',{'accountIds':ids,'requestId':'three'})
        self.host.tick(budget_ms=self.host.call_budgets['maintenance'])
        self.assertEqual([req['account_id'] for req,_ in self.host.executions],ids*6)
        for job in self.host.request('api/jobs')['jobs']:
            self.assertEqual((job['status'],job['roundCount']),('completed',2))
        self.assertEqual(len(self.host.error_log_queries),1)

    def test_dispatch_cancelled_by_host_does_not_replay_uncertain_request(self):
        self.config(maxConcurrency=1,lowConfidencePercent=0,degradedPercent=100,timeoutSeconds=6)
        self.host.additional_accounts=[{'id':'acct-two','name':'second','provider':'openai','enabled':True,'status':'normal','groups':[]}]
        ids=self.host.request('api/submit',{'accountIds':['acct-test','acct-two'],'requestId':'disconnect'})['submitted']
        call=self.host.start_call('management.handle',{'method':'POST','path':'api/dispatch','query':'',
            'content_type':'application/json','headers':[]},raw({}),timeout_ms=self.host.call_budgets['management'])
        while True:
            meta,data,body=self.host.receive()
            self.assertEqual(meta['type'],'callback')
            if meta['method']=='host.model.stream_read':
                current=self.host.request('api/bootstrap')
                changed=dict(current['config'],skipDetectConfirm=True)
                saved=self.host.request('api/config',{'config':changed,'revision':current['configRevision']})
                self.assertEqual(self.host.closes,0)
                self.host.send({'type':'cancel','id':call})
                break
            result,out=self.host.callback(meta['method'],data,body)
            self.host.send({'type':'result','id':meta['id']},result,out)
        meta,_,_=self.host.receive()
        self.assertEqual((meta['type'],meta['id']),('cancelled',call))
        self.host.tick(budget_ms=self.host.call_budgets['maintenance'])
        self.assertEqual([self.host.request('api/report?id='+i)['status'] for i in ids],['interrupted','completed'])
        self.assertEqual([req['account_id'] for req,_ in self.host.executions],['acct-test','acct-two'])
        after=self.host.request('api/bootstrap')
        self.assertEqual(after['config'],changed)
        self.assertEqual(after['configRevision'],saved['revision'])

    def test_dispatch_refills_idle_slot_before_slow_peer_finishes(self):
        ids=['acct-test','acct-two','acct-three']
        self.host.additional_accounts=[{'id':i,'name':i,'provider':'openai','enabled':True,'status':'normal','groups':[]} for i in ids[1:]]
        self.config(maxConcurrency=2,lowConfidencePercent=0,degradedPercent=100)
        self.host.request('api/submit',{'accountIds':ids,'requestId':'refill'})
        original=self.host.callback
        delayed=False
        def callback(method,p,body):
            nonlocal delayed
            if method=='host.model.execute_stream' and not delayed:
                delayed=True
                self.host.callback_response_delay=1.5
            if method=='host.model.execute_stream' and p['account_id']=='acct-three':
                self.assertTrue(self.host.timers[0].is_alive())
                jobs=[j['value'] for (ns,_),j in self.host.state.items() if ns=='jobs']
                self.assertEqual(sum(j['pendingProbe'] for j in jobs),2)
                self.assertEqual(sum(j['status']=='completed' for j in jobs),1)
            return original(method,p,body)
        self.host.callback=callback
        self.host.request('api/dispatch',{})
        self.assertEqual(len(self.host.executions),3)
        self.assertTrue(all(j['status']=='completed' for j in self.host.request('api/jobs')['jobs']))

    def test_retry_due_without_snapshot_change_allows_fresh_dispatch(self):
        self.config(retryDelaySeconds=1,failureRetries=1,lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit()
        self.host.fail_model=True
        self.host.tick(budget_ms=30000)
        waiting=self.host.request('api/progress')
        self.assertFalse(waiting['dispatchReady'])
        self.assertEqual(len(self.host.executions),1)
        time.sleep(1.1)
        ready=self.host.request('api/progress?since='+waiting['revision'])
        self.assertFalse(ready['changed'])
        self.assertTrue(ready['dispatchReady'])
        self.host.fail_model=False
        self.host.request('api/dispatch',{})
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        self.assertEqual(len(self.host.executions),2)

    def test_maintenance_is_not_skipped_during_account_lookup(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit()
        self.host.call_budgets['management']=6000
        original=self.host.callback
        overlapping=[]
        def callback(method,p,body):
            if not overlapping and method=='host.http.dispatch' and p['uri'].startswith('/api/admin/accounts?'):
                # First paint must not wait for the account directory.
                self.assertEqual(self.host.request('api/bootstrap')['config']['keyId'],'key-test')
                overlapping.append(self.host.start_call('plugin.reconcile',stage='maintenance',timeout_ms=180000))
                self.host.callback_response_delay=0.1
            return original(method,p,body)
        self.host.callback=callback
        self.assertEqual(self.host.request('api/accounts')['accounts'][0]['id'],'acct-test')
        self.assertEqual(len(overlapping),1)
        self.host.finish_call(overlapping[0],'plugin.reconcile')
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        self.assertEqual(len(self.host.executions),1)

    def test_config_during_probe_is_durable_and_applies_to_the_next_job(self):
        self.config(requestModel='gpt-6.1-sol',lowConfidencePercent=0,degradedPercent=100,
                    timeoutSeconds=6,failureRetries=0)
        identity=self.submit()
        original=self.host.callback
        saved=[]
        def callback(method,p,body):
            if method=='host.model.stream_read':
                # Withhold the response until all nested RPCs finish. A serialized
                # implementation can only proceed by timing out the model call.
                before=self.host.request('api/bootstrap')
                revision=before['configRevision']
                self.assertEqual(before['jobs'][0]['status'],'running')
                self.assertEqual(self.host.request('api/accounts')['accounts'][0]['id'],'acct-test')
                changed=dict(before['config'],requestModel='gpt-5.6-luna')
                self.assertIn(changed['requestModel'],self.host.request('api/models?keyId=key-test')['models'])
                preview=self.host.request('api/config/preview',{'config':changed})
                self.assertEqual(preview['config'],changed)
                result=self.host.request('api/config',{'config':changed,'revision':revision})
                self.assertEqual(result,{'revision':revision+1,'config':changed})
                self.assertEqual(self.host.state[('control','main')]['value']['config'],changed)
                stale=self.host.request('api/config',{'config':before['config'],'revision':revision},ok=False)
                self.assertIn('配置已由其他页面更新',stale['error']['message'])
                current=self.host.request('api/bootstrap')
                self.assertEqual(current['configRevision'],revision+1)
                self.assertEqual(current['config'],changed)
                self.assertEqual(current['jobs'][0]['status'],'running')
                self.assertEqual(self.host.closes,0)
                saved.append(result)
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick()
        self.host.callback=original
        self.assertEqual(len(saved),1)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed')
        self.assertEqual(report['config']['requestModel'],'gpt-6.1-sol')
        control=self.host.state[('control','main')]['value']
        self.assertEqual(control['config'],saved[0]['config'])
        self.assertEqual(control['configRevision'],saved[0]['revision'])
        self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':'after-config'})
        self.host.tick()
        self.assertEqual([p['model'] for p,_ in self.host.executions],['gpt-6.1-sol','gpt-5.6-luna'])

    def test_failed_config_write_during_probe_preserves_revision_and_inflight_job(self):
        self.config(lowConfidencePercent=0,degradedPercent=100,timeoutSeconds=6,failureRetries=0)
        identity=self.submit()
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                before=self.host.request('api/bootstrap')
                change={'config':dict(before['config'],skipDetectConfirm=True),'revision':before['configRevision']}
                self.host.fail_put=lambda key,_: key==('control','main')
                try:
                    self.host.request('api/config',change,ok=False)
                finally:
                    self.host.fail_put=None
                after=self.host.request('api/bootstrap')
                self.assertEqual(after['config'],before['config'])
                self.assertEqual(after['configRevision'],before['configRevision'])
                self.assertEqual(after['jobs'][0]['status'],'running')
                self.host.request('api/config',change)
                self.assertEqual(self.host.closes,0)
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick()
        self.assertTrue(self.host.request('api/bootstrap')['config']['skipDetectConfirm'])
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        self.assertEqual(len(self.host.executions),1)

    def test_retention_change_prunes_immediately_when_idle(self):
        self.config(lowConfidencePercent=0,degradedPercent=100,timeoutSeconds=6)
        old=self.submit()
        self.host.tick()
        new=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':'again'})['submitted'][0]
        self.host.tick()
        self.config(retentionPerAccount=1)
        self.assertNotIn(('jobs',old),self.host.state)
        self.assertEqual(self.host.state[('control','main')]['value']['jobIds'],[new])

    def test_retention_change_defers_deletes_until_probes_are_persisted(self):
        self.config(maxConcurrency=1,lowConfidencePercent=0,degradedPercent=100,timeoutSeconds=6)
        old=self.submit()
        self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+old)['status'],'completed')
        self.host.additional_accounts=[{'id':'acct-two','name':'second','provider':'openai','enabled':True,'status':'normal','groups':[]}]
        ids=self.host.request('api/submit',{'accountIds':['acct-test','acct-two'],'requestId':'prune'})['submitted']
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read' and len(self.host.executions)==2:
                # Even one slow delete could outlast the probe's persistence budget.
                current=self.host.request('api/bootstrap')
                changed=dict(current['config'],retentionPerAccount=1)
                self.host.request('api/config',{'config':changed,'revision':current['configRevision']})
                self.assertIn(('jobs',old),self.host.state)
                self.assertEqual(self.host.state[('control','main')]['value']['config']['retentionPerAccount'],1)
                self.host.request('api/dispatch',{})
                self.assertEqual(len(self.host.executions),2)
                self.assertEqual(self.host.closes,0)
            return original(method,p,body)
        self.host.callback=callback
        self.host.request('api/dispatch',{})
        self.assertEqual([p['account_id'] for p,_ in self.host.executions],['acct-test','acct-test','acct-two'])
        self.assertEqual([self.host.request('api/report?id='+i)['status'] for i in ids],['completed','completed'])
        self.host.tick()
        self.assertNotIn(('jobs',old),self.host.state)
        self.assertEqual(self.host.state[('control','main')]['value']['jobIds'],ids)
        self.assertEqual({j['id'] for j in self.host.request('api/jobs')['jobs']},set(ids))

    def test_retry_sleep_releases_lock_and_cancel_wakes_maintenance(self):
        self.config(failureRetries=1,retryDelaySeconds=10)
        identity=self.submit()
        self.host.fail_model=True
        call=self.host.start_call('plugin.reconcile',stage='maintenance',timeout_ms=180000)
        while True:
            meta,data,body=self.host.receive()
            self.assertEqual(meta['type'],'callback')
            try:
                result,out=self.host.callback(meta['method'],data,body)
            except SimulatedFault as e:
                self.host.send({'type':'error','id':meta['id'],'error':{'code':'rejected','message':str(e),'send_state':'not_sent'}})
                continue
            self.host.send({'type':'result','id':meta['id']},result,out)
            if meta['method']=='host.state.put' and data['value'].get('nextAt',0)>0:
                break
        self.assertEqual(self.host.request('api/progress')['jobs'][0]['progress']['stage'],'waiting_retry')
        started=time.monotonic()
        self.host.request('api/accounts')
        self.host.request('api/cancel',{'id':identity})
        self.host.finish_call(call,'plugin.reconcile')
        self.assertLess(time.monotonic()-started,3)
        self.assertEqual(len(self.host.executions),1)
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'cancelled')

    def test_registration_and_queries(self):
        _,payload=self.host.call('management.register',stage='registration',timeout_ms=5000);registration=json.loads(payload);self.assertIn('api/report',[r['path'] for r in registration['routes']])
        version=json.loads((ROOT/'plugin.json').read_text())['version']
        self.assertEqual(registration['pages'][0]['description'],f'v{version} · Powered by Tau')
        self.assertIn(('POST','api/dispatch'),[(r['method'],r['path']) for r in registration['routes']])
        self.assertEqual(self.host.request('api/accounts')['accounts'][0]['groups'][0]['id'],'group-test')
        self.assertIn('gpt-6.1-sol',self.host.request('api/models?keyId=key-test')['models'])
    def test_batch_delete_history_skips_active_and_keeps_legacy_id(self):
        self.host.additional_accounts=[{'id':'acct-two','name':'second-account','provider':'openai','enabled':True,'status':'normal','planType':'plus','groups':[]}]
        self.config(lowConfidencePercent=0,degradedPercent=100)
        first=self.submit()
        second=self.host.request('api/submit',{'accountIds':['acct-two'],'requestId':'submit-two'})['submitted'][0]
        self.host.tick(2)
        for identity in [first,second]:
            self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        active=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':'submit-active'})['submitted'][0]
        result=self.host.request('api/delete',{'ids':[first,second,active,first]})
        self.assertEqual(result,{'deleted':2,'skipped':1})
        self.assertEqual([j['id'] for j in self.host.request('api/jobs')['jobs']],[active])
        self.assertNotIn(('jobs',first),self.host.state);self.assertNotIn(('jobs',second),self.host.state)
        self.host.request('api/report?id='+first,ok=False)
        self.host.request('api/delete',{'id':active},ok=False)
        self.host.request('api/cancel',{'id':active})
        self.assertEqual(self.host.request('api/delete',{'id':active}),{'ok':True,'deleted':1,'skipped':0})
        self.assertNotIn(('jobs',active),self.host.state)
        self.assertNotIn(active,self.host.request('api/bootstrap')['jobs'])
    def test_history_keeps_latest_records_per_account(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        self.host.close();state=copy.deepcopy(self.host.state)
        template=copy.deepcopy(state[('jobs',identity)]['value'])
        for key in ['samples','challenges','attempts','rounds']:template[key]=[]
        now_ms=int(time.time()*1000);ids=[]
        for i in range(500):
            job_id=f'j-history-{i:04d}';job=copy.deepcopy(template)
            job.update(id=job_id,status='completed',verdict='no_match',message='历史记录',createdAt=now_ms-100000+i,finishedAt=now_ms-50000+i)
            state[('jobs',job_id)]={'value':job,'version':1,'schema_version':1};ids.append(job_id)
        state[('control','main')]['value']['jobIds'].extend(ids)
        old=ids[0];newest=ids[-1]
        self.host=Host(state=state);self.addCleanup(self.host.close)
        self.assertEqual(len(self.host.request('api/bootstrap')['jobs']),501)
        submitted=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':'after-500-history'})['submitted'][0]
        # Default keeps the latest 10 per account: the original job plus 9 newest history records, then the new one.
        self.assertNotIn(('jobs',old),self.host.state);self.assertIn(('jobs',newest),self.host.state)
        self.host.request('api/report?id='+old,ok=False)
        jobs=self.host.request('api/jobs')['jobs'];self.assertIn(submitted,[j['id'] for j in jobs]);self.assertEqual(len(jobs),11)

    def test_large_history_management_responses_stay_within_host_limit(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.host.tick(2)
        self.host.close();state=copy.deepcopy(self.host.state)
        template=state[('jobs',identity)]['value']
        now_ms=int(time.time()*1000);ids=[]
        for i in range(1200):
            job_id=f'large-history-{i:04d}';job=copy.deepcopy(template)
            job.update(id=job_id,message='历史检测结果与错误详情'*60,createdAt=now_ms-100000+i,finishedAt=now_ms-50000+i)
            state[('jobs',job_id)]={'value':job,'version':1,'schema_version':1};ids.append(job_id)
        state[('control','main')]['value']['jobIds']=[identity,*ids]
        self.host=Host(state=state);self.addCleanup(self.host.close)
        expected=[*reversed(ids),identity]
        for path in ['api/bootstrap','api/jobs','api/progress']:
            result=self.host.request(path)
            self.assertEqual([j['id'] for j in result['jobs']],expected)
        unchanged=self.host.request('api/progress?since='+result['revision'])
        self.assertFalse(unchanged['changed']);self.assertIsNone(unchanged['jobs'])
        self.assertEqual(self.host.request('api/report?id='+ids[-1])['message'],'历史检测结果与错误详情'*60)
        self.assertEqual(len(self.host.state),len(state))
        _,payload=self.host.call('management.handle',{'method':'GET','path':'api/jobs','query':'','content_type':None,'headers':[]})
        page=json.loads(payload)['pagination']
        self.host.request('api/delete',{'id':ids[-1]})
        data,payload=self.host.call('management.handle',{'method':'GET','path':'api/jobs',
            'query':urlencode({'pageOffset':page['nextOffset'],'pageSnapshot':page['snapshot']}),
            'content_type':None,'headers':[]})
        self.assertEqual(data['status'],409)
        self.assertEqual(json.loads(payload)['error']['code'],'pagination_changed')
        self.assertEqual(len(self.host.request('api/jobs')['jobs']),1200)

    def test_accounts_dispatch_timeout_and_http_errors(self):
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.http.dispatch' and p['uri'].startswith('/api/admin/accounts?'):
                self.assertEqual(p['timeout_ms'],15000)
                return {'status':status,'version':'HTTP/1.1','headers':[],
                        'body':{'kind':'handle','handle':self.host.stream(payload)},
                        'response':None,'session':False},b''
            return original(method,p,body)
        self.host.callback=callback
        for status,payload,message in (
            (408,b'','宿主管理接口超时（HTTP 408）'),
            (504,b'<html>timeout</html>','宿主管理接口超时（HTTP 504）'),
            (503,b'','宿主管理接口失败（HTTP 503）'),
            (200,b'not json','宿主管理接口格式无效'),
        ):
            with self.subTest(status=status):
                error=self.host.request('api/accounts',ok=False)['error']
                self.assertEqual(error['message'],message)

    def test_large_account_page_stays_within_host_limit(self):
        self.host.additional_accounts=[{'id':f'large-account-{i:04d}','name':'长账户名称'*200,
            'provider':'openai','enabled':True,'status':'normal','planType':'plus','groups':[]}
            for i in range(499)]
        accounts=self.host.request('api/accounts')['accounts']
        self.assertEqual(len(accounts),500)
        self.assertEqual(len({a['id'] for a in accounts}),500)

    def test_binding_idempotency_and_completed_scoring(self):
        self.config(degradedModels=['gpt-5.6-luna'],lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.assertEqual(identity,self.submit());self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(len(report['rounds']),1);self.assertEqual(len(self.host.executions),1);self.assertFalse(report['config']['autoDisable']);self.assertEqual(self.host.disable_calls,0)
        packed=self.host.bank;packed=struct.pack('<I',len(packed))+packed+self.host.detector
        self.assertEqual(report['bankHash'],hashlib.sha256(packed).hexdigest())
    def test_batch_retests_keep_each_account_route(self):
        self.host.additional_accounts=[{'id':'acct-proxy-two','name':'second-account','provider':'openai','enabled':True,'status':'normal','planType':'plus','groups':[],'outboundProxyId':'proxy-two'}]
        self.config(lowConfidencePercent=100,degradedPercent=100,lowConfidenceRetries=1)
        ids=self.host.request('api/submit',{'accountIds':['acct-test','acct-proxy-two'],'requestId':'batch-routes'})['submitted']
        self.host.tick(20)
        for job_id,account_id in zip(ids,['acct-test','acct-proxy-two']):
            report=self.host.request('api/report?id='+job_id)
            self.assertEqual(report['status'],'completed');self.assertEqual(len(report['rounds']),2)
            executions=[params for params,_ in self.host.executions if params['account_id']==account_id]
            self.assertEqual(len(executions),2)
            for params in executions:
                self.assertEqual(params['provider'],'openai')
                self.assertEqual(set(params),{'account_id','client_key_id','model','protocol','operation','provider'})
    def test_default_timeout_allows_response_after_twenty_seconds(self):
        c=self.config(lowConfidencePercent=0,degradedPercent=100);self.assertEqual(c['timeoutSeconds'],120)
        # Isolate the configured request timeout from cold extraction, which
        # also consumes the host's 30-second budget (covered by artifact tests).
        self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':'timeout-warmup'});self.host.tick()
        self.host.model_read_delay=21;identity=self.submit();self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(len(report['attempts']),1);self.assertIsNone(report['attempts'][0]['error'])
        if report['status']=='running':
            self.assertFalse(report['pendingProbe']);self.assertEqual(len(report['samples']),1)
            self.host.tick();report=self.host.request('api/report?id='+identity)
        self.assertEqual(len(self.host.executions),2) # Warmup + one slow probe; scoring never replays it.
        self.assertEqual(report['status'],'completed');self.assertEqual(len(report['rounds']),1);self.assertEqual(self.host.closes,0)
    def test_rpc_v9_cooperative_scheduling_and_callback_consumption(self):
        self.assertEqual(self.host.protocol_version,9)
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.host.callback_response_delay=0.05
        self.host.tick(2)
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        kinds={message['type'] for message in self.host.scheduling}
        self.assertEqual(kinds,{'suspend','resume','callback_consumed'})
        self.assertFalse(self.host.pending_callbacks)
        self.assertFalse(self.host.suspended)
        self.assertEqual(len(self.host.executions),1)

    def test_declared_budget_allows_parallel_responses_after_thirty_seconds(self):
        self.assertEqual(self.host.protocol_version,9)
        self.assertEqual(self.host.call_budgets,{'maintenance':180000,'management':170000})
        self.config(lowConfidencePercent=0,degradedPercent=100,maxConcurrency=4)
        ids=['acct-test',*[f'acct-long-{i}' for i in range(3)]]
        self.host.additional_accounts=[{'id':i,'name':i,'provider':'openai','enabled':True,'status':'normal','groups':[]} for i in ids[1:]]
        submitted=self.host.request('api/submit',{'accountIds':ids,'requestId':'parallel-after-thirty'})['submitted']
        self.host.model_response_delay=31
        self.host.tick(budget_ms=self.host.call_budgets['maintenance'])
        for identity in submitted:
            report=self.host.request('api/report?id='+identity)
            self.assertEqual(report['status'],'completed')
            self.assertEqual(len(report['attempts']),1)
            self.assertIsNone(report['attempts'][0]['error'])
            diagnostics=report['attempts'][0]['diagnostics']
            self.assertGreaterEqual(diagnostics['elapsedMs'],31000)
            self.assertGreaterEqual(diagnostics['budgetMs'],119000)
            self.assertLessEqual(diagnostics['budgetMs'],120000)
        self.assertEqual(len(self.host.executions),4)
        self.assertEqual(self.host.closes,0)

    def test_declared_budget_allows_response_after_old_sdk_cap(self):
        self.config(timeoutSeconds=150,lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.host.model_response_delay=121
        self.host.tick(budget_ms=self.host.call_budgets['maintenance'])
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed')
        self.assertEqual(len(report['attempts']),1)
        self.assertIsNone(report['attempts'][0]['error'])
        self.assertGreaterEqual(report['attempts'][0]['diagnostics']['elapsedMs'],121000)
        self.assertGreaterEqual(report['attempts'][0]['diagnostics']['budgetMs'],149000)
        self.assertEqual(len(self.host.executions),1)
        self.assertEqual(self.host.closes,0)

    def test_late_response_scores_in_same_callback(self):
        # A response at 28.7s must use the extended request window and score
        # immediately, without waiting for another maintenance callback.
        self.config(lowConfidencePercent=0,degradedPercent=100)
        self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':'waiting-score-warmup'});self.host.tick()
        for _ in range(4):
            if all(j['status'] not in ('queued','running') for j in self.host.request('api/jobs')['jobs']):break
            self.host.tick()
        identity=self.submit();self.host.model_read_delay=28.7
        self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed')
        self.assertEqual(len(report['attempts']),1);self.assertIsNone(report['attempts'][0]['error']);self.assertEqual(len(report['rounds']),1)
        self.assertGreater(report['attempts'][0]['diagnostics']['budgetMs'],28500)
        self.assertLessEqual(report['attempts'][0]['diagnostics']['budgetMs'],29400)
        self.host.model_read_delay=0;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed');self.assertEqual(len(report['rounds']),1)
        self.assertEqual(len(self.host.executions),2) # Warmup + one slow probe; scoring never replays it.
    def test_detection_finishes_without_usage_queries(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.host.tick(2)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed')
        self.assertNotIn('usage',report)
        self.assertNotIn('usage',self.host.request('api/jobs')['jobs'][0])
        self.assertNotIn('usage',self.host.request('api/progress')['jobs'][0])
        self.assertNotIn('usage',report['attempts'][0])
        self.assertNotIn('costCheckedAt',report['attempts'][0])
        self.host.request('api/costs',{'ids':[identity]},ok=False)

    def test_legacy_usage_fields_do_not_break_history_after_restart(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.host.tick(2)
        before=self.host.request('api/report?id='+identity)
        state=copy.deepcopy(self.host.state);self.host.close()
        attempt=state[('jobs',identity)]['value']['attempts'][0]
        attempt.update(usage={'complete':False,'costs':[{'currency':'USD','estimatedAmount':'0.12'}]},costCheckedAt=123)
        self.host=Host(state=state);self.addCleanup(self.host.close)
        restored=self.host.request('api/report?id='+identity)
        # Use the upgrade check's tolerance for JSON float round trips.
        from upgrade_smoke import equivalent
        equivalent(before,restored)
        self.host.tick()
        self.assertEqual(len(self.host.executions),0)
        self.assertNotIn('usage',self.host.request('api/bootstrap')['jobs'][0])

    def test_scoring_defers_only_when_saving_consumes_remaining_budget(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':'defer-warmup'});self.host.tick()
        identity=self.submit();original=self.host.callback;delayed=[]
        def callback(method,p,body):
            if method=='host.state.put' and p['namespace']=='jobs' and p['key']==identity and p['value']['samples'] and not delayed:
                delayed.append(True);self.host.callback_response_delay=0.7
            return original(method,p,body)
        self.host.callback=callback;self.host.model_read_delay=8.7;self.host.tick(budget_ms=10000)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'running');self.assertEqual(report['progress']['stage'],'waiting_score')
        self.assertEqual(len(self.host.state[('jobs',identity)]['value']['samples']),1)
        self.host.model_read_delay=0;self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        self.assertEqual(len(self.host.executions),2)

    def test_unlimited_and_large_timeout_complete_without_overflow(self):
        for seconds in [0,3600,2**40,2**64-1]:
            with self.subTest(seconds=seconds):
                self.config(timeoutSeconds=seconds,lowConfidencePercent=0,degradedPercent=100)
                identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':f'timeout-{seconds}'})['submitted'][0]
                self.host.tick(6);report=self.host.request('api/report?id='+identity)
                self.assertEqual(report['config']['timeoutSeconds'],seconds)
                self.assertEqual(report['status'],'completed');self.assertEqual(len(report['rounds']),1)
        self.host.close();self.host=Host(state=self.host.state);self.addCleanup(self.host.close)
        self.assertEqual(self.host.request('api/bootstrap')['config']['timeoutSeconds'],2**64-1)
    def test_custom_short_timeout_closes_stream(self):
        self.config(timeoutSeconds=1,failureRetries=0);self.host.model_read_delay=2
        identity=self.submit();self.host.tick();report=self.host.request('api/report?id='+identity)
        self.assertIn('超时',report['attempts'][0]['error']);self.assertEqual(self.host.closes,1)
        self.assertEqual(self.host.disable_calls,0)
    def test_low_confidence_budget(self):
        self.config(lowConfidencePercent=100,degradedPercent=100,lowConfidenceRetries=2);identity=self.submit();self.host.tick(16)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(len(report['rounds']),3);self.assertEqual(report['verdict'],'inconclusive');self.assertEqual(len(self.host.executions),3);self.assertEqual(self.host.disable_calls,0)
    def test_auth_error_does_not_disable_or_leak(self):
        self.config(autoDisable=True,failureRetries=0);self.host.fail_model=True;identity=self.submit();self.host.tick(3)
        report=self.host.request('api/report?id='+identity);self.assertEqual(report['status'],'failed');self.assertEqual(len(self.host.executions),1);self.assertNotIn('secret',json.dumps(report));self.assertEqual(self.host.disable_calls,0)
    def test_cancel_and_restart(self):
        self.config(lowConfidencePercent=100,degradedPercent=100);identity=self.submit();self.host.tick();self.host.request('api/cancel',{'id':identity});self.host.tick(2);self.assertEqual(len(self.host.executions),1)
        self.config(lowConfidencePercent=0,degradedPercent=100)
        self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':'restart-two'});state=self.host.state;self.host.close();self.host=Host(state=state);self.addCleanup(self.host.close)
        self.assertEqual(self.host.request('api/jobs')['jobs'][0]['status'],'queued')
        self.host.tick(2)
        self.assertEqual(self.host.request('api/jobs')['jobs'][0]['status'],'completed')
        self.assertEqual(len(self.host.executions),1)
    def test_update_atomicity_rollback_and_running_snapshot(self):
        self.config();identity=self.submit();self.host.tick()
        old=self.host.request('api/bootstrap')['banks']['active'];mutate_bank(self.host,built_at='2026-12-18T00:00:00Z')
        checked=self.host.request('api/banks/check',{});self.assertIsNotNone(checked['update']['available'])
        applied=self.host.request('api/banks/apply',{});self.assertNotEqual(old['hash'],applied['active']['hash'])
        self.assertEqual(self.host.request('api/report?id='+identity)['bankHash'],old['hash'])
        self.assertEqual(self.host.request('api/banks/rollback',{})['active']['hash'],old['hash'])
        self.host.fail_download=True;failed=self.host.request('api/banks/check',{});self.assertIsNotNone(failed['update']['error']);self.assertEqual(failed['active']['hash'],old['hash'])

    def test_large_bank_rotation_and_failed_staging_preserve_rollback(self):
        def candidate(version):
            mutate_bank(self.host,built_at=version)
            result=self.host.request('api/banks/check',{})['update']
            self.assertIsNone(result['error'])
            self.assertGreater(result['available']['storedBytes'],8*1024*1024)
            return result['available']['hash']
        for version,slot in [('first',0),('second',1)]:
            expected=candidate(version)
            active=self.host.request('api/banks/apply',{})['active']
            self.assertEqual((active['hash'],active['slot']),(expected,slot))
            if not slot:first=expected
        second=expected
        third=candidate('third')
        self.host.fail_put=lambda key,value:key[0]=='banks_c' and key[1].endswith('-2')
        self.host.request('api/banks/apply',{},ok=False)
        self.host.fail_put=None
        banks=self.host.request('api/bootstrap')['banks']
        self.assertEqual((banks['active']['hash'],banks['previous']['hash']),(second,first))
        self.assertFalse(any(ns=='banks_c' for ns,_ in self.host.state))
        self.assertEqual(self.host.request('api/banks/rollback',{})['active']['hash'],first)
        self.assertEqual(self.host.request('api/banks/rollback',{})['active']['hash'],second)
        banks=self.host.request('api/banks/apply',{})
        self.assertEqual((banks['active']['hash'],banks['previous']['hash']),(third,second))
        self.assertFalse(any(ns=='banks' for ns,_ in self.host.state))
        for bank in [banks['active'],banks['previous']]:
            namespace=['banks','banks_b','banks_c'][bank['slot']]
            records=[r['value'] for (ns,k),r in self.host.state.items() if ns==namespace]
            self.assertEqual(len(records),bank['chunks'])
            self.assertEqual(sum(len(raw(v)) for v in records),bank['storedBytes'])
            self.assertLessEqual(bank['storedBytes'],banks['capacityBytes'])
        b=self.host.request('api/bootstrap')
        self.host.request('api/banks/downgrade',{'revision':b['configRevision']},ok=False)
        cleared=self.host.request('api/banks/downgrade',{'confirm':'2.2.1','revision':b['configRevision']})
        self.assertTrue(cleared['active']['commit'].startswith('a55d4bb'))
        self.assertFalse(any(ns.startswith('banks') for ns,_ in self.host.state))

    def test_rejects_incompatible_bank_and_rule_conflict(self):
        self.config();old=self.host.request('api/bootstrap')['banks']['active']['hash'];b=json.loads(self.host.bank);b['schema']='unknown';self.host.bank=raw(b)
        failed=self.host.request('api/banks/check',{});self.assertIsNotNone(failed['update']['error']);self.assertEqual(failed['active']['hash'],old)
        self.host.bank=(LMFPD/"bundle.json").read_bytes();mutate_bank(self.host,rename=('gpt-5.6-luna','gpt-5.6-luna-renamed'));self.host.request('api/banks/check',{})
        conflict=self.host.request('api/banks/apply',{},ok=False);self.assertIn('gpt-5.6-luna',conflict['error']['message']);self.assertEqual(self.host.request('api/bootstrap')['banks']['active']['hash'],old)
    def test_batch_group_moves_only_eligible_selected_accounts(self):
        self.config(normalGroupId='group-test',targetGroupId='group-degraded')
        self.submit()  # acct-test is busy
        self.host.additional_accounts=[
            {'id':'disabled','provider':'openai','enabled':False,'groups':[]},
            {'id':'multiple','provider':'openai','enabled':True,'groups':self.host.groups},
            {'id':'already','provider':'openai','enabled':True,'groups':[self.host.groups[1]]},
            {'id':'other','provider':'other','enabled':True,'groups':[]},
            {'id':'unselected','provider':'openai','enabled':True,'groups':[]},
        ]
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.http.dispatch' and p['uri']=='/api/admin/accounts/batch-update':
                self.host.updates.append(json.loads(body))
                return {'status':200,'version':'HTTP/1.1','headers':[],'body':{'kind':'handle',
                        'handle':self.host.stream(raw({'code':200,'data':{'accountIds':json.loads(body)['accountIds']}}))},
                        'response':None,'session':False},b''
            return original(method,p,body)
        self.host.callback=callback
        ids=['acct-test','disabled','multiple','already','other','missing']
        result=self.host.request('api/move-degraded',{'accountIds':ids,'targetGroupId':'group-degraded'})
        self.assertEqual(result['movedIds'],['disabled','multiple'])
        self.assertEqual(self.host.updates,[{'accountIds':['disabled','multiple'],'groupIds':['group-degraded']}])
        skipped=self.host.request('api/move-degraded',{'accountIds':['acct-test','already'],'targetGroupId':'group-degraded'})
        self.assertEqual(skipped['movedIds'],[])
        self.assertEqual(len(self.host.updates),1)
        normal=self.host.request('api/move-normal',{'accountIds':['disabled','already'],'targetGroupId':'group-test'})
        self.assertEqual(normal['movedIds'],['disabled','already'])
        self.assertEqual(self.host.updates[1],{'accountIds':['disabled','already'],'groupIds':['group-test']})

    def test_batch_group_rejects_invalid_input_stale_target_and_host_failure(self):
        self.config(normalGroupId='group-test')
        move={'accountIds':['acct-test'],'targetGroupId':'group-test'}
        self.host.request('api/move-degraded',move,ok=False)
        for ids in [None,[],[''],['acct-test','acct-test'],[str(i) for i in range(1001)]]:
            self.host.request('api/move-normal',dict(move,accountIds=ids),ok=False)
        self.host.request('api/move-normal',dict(move,accountId='acct-test'),ok=False)
        self.host.request('api/move-normal',dict(move,targetGroupId='group-degraded'),ok=False)
        self.assertEqual(self.host.updates,[])
        self.host.memberships=['group-degraded']
        self.host.fail_move=True
        self.host.request('api/move-normal',move,ok=False)
        self.assertEqual(self.host.memberships,['group-degraded'])
        self.assertTrue(self.host.enabled)

    def test_move_normal_replaces_groups_without_touching_scheduling(self):
        self.host.request('api/move-normal',{'accountId':'acct-test'},ok=False)  # no normal group configured
        b=self.host.request('api/bootstrap');c=b['config'];c.update(keyId='key-test',normalGroupId='missing-group')
        bad=self.host.request('api/config',{'config':c,'revision':b['configRevision']},ok=False)
        self.assertIn('正常分组不存在',bad['error']['message'])
        self.config(normalGroupId='group-test');self.host.memberships=['group-degraded']
        self.assertTrue(self.host.request('api/move-normal',{'accountId':'acct-test'})['moved'])
        self.assertEqual(self.host.memberships,['group-test'])
        self.assertEqual(self.host.updates[-1],{'accountIds':['acct-test'],'groupIds':['group-test']})
        self.assertTrue(self.host.enabled);self.assertEqual(self.host.disable_calls,0)
        updates=len(self.host.updates)
        self.assertFalse(self.host.request('api/move-normal',{'accountId':'acct-test'})['moved'])
        self.assertEqual(len(self.host.updates),updates)
        # An account under detection is not moved.
        self.host.memberships=['group-degraded'];self.submit()
        busy=self.host.request('api/move-normal',{'accountId':'acct-test'},ok=False)
        self.assertIn('正在检测',busy['error']['message']);self.assertEqual(self.host.memberships,['group-degraded'])
    def memberships(self):return sorted(self.host.memberships)
    def normal_group_setup(self):
        self.host.groups.extend([{'id':'group-extra','name':'第二正常组'},{'id':'pending','name':'待测试'}])

    def test_original_groups_survive_restart_and_validate_destination(self):
        self.normal_group_setup()
        self.config(targetGroupId='group-degraded')
        self.host.enabled=False
        self.host.memberships=['group-test','group-extra']
        self.host.request('api/move-degraded',{'accountId':'acct-test'})
        self.host.close()
        self.host=Host(state=self.host.state);self.addCleanup(self.host.close)
        self.normal_group_setup()
        self.host.memberships=['group-degraded'];self.host.enabled=False
        def account():return self.host.request('api/accounts')['accounts'][0]
        self.assertEqual(account()['originalGroupIds'],['group-test','group-extra'])
        move=dict(accountIds=['acct-test'],targetGroupIds=['group-extra','group-test'])
        self.host.request('api/move-original',dict(move,targetGroupIds=['group-test']),ok=False)
        self.host.memberships=['pending']
        self.assertNotIn('originalGroupIds',account())
        self.host.request('api/move-original',move,ok=False)
        self.host.memberships=['group-degraded']
        self.assertEqual(self.host.updates,[])
        self.assertEqual(self.host.request('api/move-original',move)['movedIds'],['acct-test'])
        self.assertEqual(self.memberships(),['group-extra','group-test'])
        self.assertFalse(self.host.enabled)
        self.assertNotIn('originalGroupIds',account())
        self.host.memberships=['group-degraded']
        self.host.request('api/move-original',move,ok=False)

    def test_batch_original_groups_must_match_every_account(self):
        self.config(targetGroupId='group-degraded')
        second=dict(id='other',provider='openai',enabled=True,groups=[])
        self.host.additional_accounts=[second]
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.http.dispatch' and p['uri']=='/api/admin/accounts/batch-update':
                update=json.loads(body)
                if 'other' in update['accountIds']:
                    second['groups']=[dict(id=g,name=g) for g in update['groupIds']]
                    update['accountIds'].remove('other')
                    body=raw(update)
            return original(method,p,body)
        self.host.callback=callback
        move=dict(accountIds=['acct-test','other'],targetGroupIds=['group-degraded'])
        self.host.request('api/move-degraded',move)
        self.assertEqual([a['originalGroupIds'] for a in self.host.request('api/accounts')['accounts']],[['group-test'],[]])
        self.host.request('api/move-original',dict(move,targetGroupIds=['group-test']),ok=False)
        self.assertEqual(self.host.move_calls,1)
        self.assertEqual(second['groups'][0]['id'],'group-degraded')
        self.assertEqual(self.host.memberships,['group-degraded'])

    def test_original_groups_require_complete_account_data(self):
        self.config(targetGroupId='group-degraded')
        self.host.additional_accounts=[dict(id='other',provider='openai',enabled=True)]
        result=self.host.request('api/move-degraded',dict(accountIds=['other'],targetGroupIds=['group-degraded']),ok=False)
        self.assertIn('账户分组信息缺失',result['error']['message'])
        self.assertEqual(self.host.updates,[])

    def test_restore_original_ungrouped(self):
        self.host.memberships=[]
        job=self.run_restore_check(restoreOriginal=True,normalGroupId='')
        self.assertEqual(job['groupState'],'moved')
        self.assertEqual(self.host.request('api/report?id='+job['id'])['originalGroupIds'],[])
        self.assertEqual([u['groupIds'] for u in self.host.updates],[['pending'],[]])

    def test_original_groups_ungrouped_and_storage_failure(self):
        self.config(targetGroupId='group-degraded')
        self.host.memberships=[]
        move=dict(accountIds=['acct-test'],targetGroupIds=['group-degraded'])
        self.host.fail_put=lambda key,_:key[1].startswith('origins-')
        self.host.request('api/move-degraded',move,ok=False)
        self.assertEqual(self.host.updates,[])
        self.host.fail_put=None
        self.host.request('api/move-degraded',move)
        self.assertEqual(self.host.request('api/accounts')['accounts'][0]['originalGroupIds'],[])
        self.host.request('api/move-original',dict(move,targetGroupIds=[]))
        self.assertEqual(self.host.memberships,[])

    def test_restore_original_groups_across_rechecks_and_history_deletion(self):
        self.normal_group_setup()
        self.host.memberships=['group-test','group-extra']
        self.config(moveBeforeDetection=True,pendingGroupId='pending',autoRestore=True,
                    restoreOriginal=True,autoMoveGroup=True,targetGroupId='group-degraded',detectionMethod='top_p')
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                return model_events({'type':'response.completed','response':{'top_p':0.98 if len(self.host.executions)==1 else 1}},end=True)
            return original(method,p,body)
        self.host.callback=callback
        first=self.submit();self.host.tick(2)
        self.assertEqual(self.host.memberships,['group-degraded'])
        self.host.request('api/delete',{'id':first})
        second=self.host.request('api/submit',dict(accountIds=['acct-test'],requestId='recheck'))['submitted'][0]
        self.config(restoreOriginal=False,normalGroupId='group-test')
        self.host.tick(2)
        report=self.host.request('api/report?id='+second)
        self.assertEqual(report['message'],'未降智；已移回原分组')
        self.assertEqual(report['originalGroupIds'],['group-test','group-extra'])
        self.assertEqual([u['groupIds'] for u in self.host.updates],[['pending'],['group-degraded'],['pending'],['group-test','group-extra']])

    def test_restore_original_deleted_group_and_retry(self):
        extra=dict(id='extra',name='extra')
        self.host.groups.append(extra)
        self.host.memberships=['extra','group-test']
        job=self.run_restore_check(lambda:self.host.groups.remove(extra),restoreOriginal=True,normalGroupId='')
        self.assertEqual(job['groupState'],'failed')
        self.assertIn('原分组不存在',job['message'])
        self.assertEqual(self.host.memberships,['pending'])
        self.host.groups.append(dict(id='extra',name='extra'))
        self.host.request('api/retry-group',{'id':job['id']})
        self.assertEqual(self.host.memberships,['extra','group-test'])
        self.assertEqual(len(self.host.executions),1)

    def test_restore_original_missing_record_does_not_use_normal(self):
        self.host.memberships=['pending']
        job=self.run_restore_check(restoreOriginal=True)
        self.assertEqual(job['groupState'],'failed')
        self.assertIn('无历史原分组信息',job['message'])
        self.assertEqual(self.host.updates,[])

    def test_legacy_isolation_groups_never_become_original(self):
        self.host.memberships=['group-degraded']
        job=self.run_restore_check(restoreOriginal=True,targetGroupId='group-degraded')
        self.assertEqual(job['groupState'],'failed')
        self.assertIn('无历史原分组信息',job['message'])
        self.assertEqual(self.host.memberships,['pending'])
        self.config(manualRestoreOriginal=True,autoRestore=False,moveBeforeDetection=False)
        self.host.request('api/move-degraded',dict(accountId='acct-test'))
        self.assertNotIn('originalGroupIds',self.host.request('api/accounts')['accounts'][0])
        for target in [['pending'],['group-degraded'],[]]:
            result=self.host.request('api/move-original',dict(accountIds=['acct-test'],targetGroupIds=target),ok=False)
            self.assertIn('无历史原分组信息',result['error']['message'])
        self.assertEqual([u['groupIds'] for u in self.host.updates],[['pending'],['group-degraded']])

    def test_manual_original_after_pending_and_degraded_with_auto_restore_off(self):
        self.normal_group_setup()
        self.host.memberships=['group-test','group-extra']
        self.config(moveBeforeDetection=True,pendingGroupId='pending',targetGroupId='group-degraded',
                    normalGroupId='group-test',autoRestore=False)
        self.submit()
        self.host.tick(2)
        self.assertEqual(self.host.memberships,['pending'])
        def original():return self.host.request('api/accounts')['accounts'][0]['originalGroupIds']
        self.assertEqual(original(),['group-test','group-extra'])
        self.host.request('api/move-degraded',dict(accountId='acct-test'))
        self.config(manualRestoreOriginal=True)
        cfg=self.host.request('api/bootstrap')['config']
        self.assertTrue(cfg['manualRestoreOriginal'])
        self.assertFalse(cfg.get('restoreOriginal'))
        self.host.request('api/move-normal',dict(accountId='acct-test'),ok=False)
        self.assertEqual(original(),['group-test','group-extra'])
        self.host.request('api/move-original',dict(accountIds=['acct-test'],targetGroupIds=original()))
        self.assertEqual(self.memberships(),['group-extra','group-test'])
        self.host.memberships=['group-extra']
        self.host.request('api/move-degraded',dict(accountId='acct-test'))
        self.assertEqual(original(),['group-extra'])

    def test_auto_degraded_saves_original_without_pending(self):
        self.normal_group_setup()
        self.host.memberships=['group-extra']
        self.confirmed_config(autoMoveGroup=True,targetGroupId='group-degraded',normalGroupId='group-test')
        self.submit()
        self.host.tick(2)
        self.assertEqual(self.host.memberships,['group-degraded'])
        self.assertEqual(self.host.request('api/accounts')['accounts'][0]['originalGroupIds'],['group-extra'])

    def test_unapplied_batch_move_keeps_original_at_pending_group(self):
        self.run_restore_check(autoRestore=False,targetGroupId='group-degraded')
        self.assertEqual(self.host.memberships,['pending'])
        self.host.ignore_move=True
        self.host.request('api/move-degraded',dict(accountIds=['acct-test'],targetGroupIds=['group-degraded']))
        self.assertEqual(self.host.request('api/accounts')['accounts'][0]['originalGroupIds'],['group-test'])
        self.host.ignore_move=False
        self.host.request('api/move-original',dict(accountIds=['acct-test'],targetGroupIds=['group-test']))
        self.assertEqual(self.host.memberships,['group-test'])

    def test_multiple_normal_groups_are_normalized_on_save(self):
        self.normal_group_setup()
        self.config(normalGroupIds=['group-test','group-extra','group-test'])
        saved=self.host.request('api/bootstrap')['config']
        self.assertEqual(saved['normalGroupIds'],['group-test','group-extra'])
        self.assertEqual(saved['normalGroupId'],'')
        # One selection keeps the wire format older versions understand.
        self.config(normalGroupIds=['group-extra'])
        saved=self.host.request('api/bootstrap')['config']
        self.assertEqual(saved['normalGroupId'],'group-extra')
        self.assertNotIn('normalGroupIds',saved)
        b=self.host.request('api/bootstrap')
        bad=self.host.request('api/config',{'config':dict(b['config'],normalGroupIds=['group-test','missing-group']),
                                           'revision':b['configRevision']},ok=False)
        self.assertIn('正常分组不存在',bad['error']['message'])
        for invalid in (['group-test',''],['group-test','has space'],[f'g{i}' for i in range(101)]):
            self.host.request('api/config/preview',{'config':{'normalGroupIds':invalid}},ok=False)
        restore=dict(moveBeforeDetection=True,pendingGroupId='pending',autoRestore=True,targetGroupId='group-degraded')
        for overlap in ('pending','group-degraded'):
            self.host.request('api/config/preview',{'config':dict(restore,normalGroupIds=['group-test',overlap])},ok=False)
        self.host.request('api/config/preview',{'config':dict(restore,normalGroupIds=['group-test','group-extra'])})
        plan=self.plan('recover','group-test')
        self.host.request('api/config/preview',{'config':dict(restore,schedules=[plan],keyId='key-test',normalGroupIds=['group-test','group-degraded'])},ok=False)

    def test_move_normal_joins_every_selected_group(self):
        self.normal_group_setup();self.config(normalGroupIds=['group-test','group-extra'])
        # Membership of only one selected group still needs the move.
        self.assertTrue(self.host.request('api/move-normal',{'accountId':'acct-test'})['moved'])
        self.assertEqual(self.memberships(),['group-extra','group-test'])
        self.assertEqual(self.host.updates[-1],{'accountIds':['acct-test'],'groupIds':['group-test','group-extra']})
        updates=len(self.host.updates)
        self.host.memberships=['group-extra','group-test']  # CPR may return another order.
        self.assertFalse(self.host.request('api/move-normal',{'accountId':'acct-test'})['moved'])
        move={'accountIds':['acct-test'],'targetGroupIds':['group-extra','group-test']}
        self.assertEqual(self.host.request('api/move-normal',move)['movedIds'],[])
        self.assertEqual(len(self.host.updates),updates)
        self.host.memberships=['group-degraded','group-test','group-extra']
        for stale in (['group-test'],['group-test','group-degraded']):
            self.host.request('api/move-normal',dict(move,targetGroupIds=stale),ok=False)
        self.host.request('api/move-normal',{'accountIds':['acct-test'],'targetGroupId':'group-test'},ok=False)
        self.assertEqual(len(self.host.updates),updates)
        self.assertEqual(self.host.request('api/move-normal',move)['movedIds'],['acct-test'])
        self.assertEqual(self.memberships(),['group-extra','group-test'])
        # A selected group deleted in the host stops the move.
        self.host.memberships=['group-degraded']
        self.host.groups=[g for g in self.host.groups if g['id']!='group-extra']
        self.host.request('api/move-normal',{'accountId':'acct-test'},ok=False)
        self.assertEqual(self.host.memberships,['group-degraded'])

    def test_request_log_restore_multiple_normal_groups(self):
        self.host.groups.append({'id':'group-extra','name':'第二正常组'})
        job=self.run_restore_check(normalGroupId='',normalGroupIds=['group-test','group-extra'])
        self.assertEqual((job['verdict'],job['groupState']),('no_match','moved'))
        self.assertEqual([u['groupIds'] for u in self.host.updates],[['pending'],['group-test','group-extra']])
        report=self.host.request('api/report?id='+job['id'])
        self.assertEqual(report['config']['normalGroupIds'],['group-test','group-extra'])

    def test_plan_restores_multiple_normal_groups(self):
        self.normal_group_setup()
        plan=self.plan('recovery','group-degraded')
        self.config(schedules=[plan],moveBeforeDetection=True,pendingGroupId='pending',autoRestore=True,detectionMethod='audio',normalGroupIds=['group-test','group-extra']);self.host.memberships=['group-degraded']
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                return model_events({'type':'error','error':{'code':'audio_too_short'}},end=True)
            return original(method,p,body)
        self.host.callback=callback
        self.assertEqual(self.run_plan('recovery')['submitted'],1)
        self.host.tick(2)
        self.assertEqual(self.memberships(),['group-extra','group-test'])
        self.assertEqual(self.host.request('api/jobs')['jobs'][0]['groupState'],'moved')

    def test_manual_job_snapshot_omits_normal_group_list_and_downgrade_keeps_one(self):
        self.normal_group_setup();self.config(normalGroupIds=['group-test','group-extra'])
        identity=self.submit()
        self.assertNotIn('normalGroupIds',self.host.request('api/report?id='+identity)['config'])
        self.host.tick(2)
        b=self.host.request('api/bootstrap')
        self.host.request('api/banks/downgrade',{'confirm':'2.2.1','revision':b['configRevision']})
        saved=self.host.request('api/bootstrap')['config']
        self.assertEqual(saved['normalGroupId'],'group-test')
        self.assertNotIn('normalGroupIds',saved)

    def test_manual_move_to_degraded_with_automation_disabled(self):
        missing=self.host.request('api/move-degraded',{'accountId':'acct-test'},ok=False)
        self.assertIn('选择降智目标分组',missing['error']['message'])
        b=self.host.request('api/bootstrap')
        bad=self.host.request('api/config',{'config':dict(b['config'],keyId='key-test',targetGroupId='missing-group'),
                                           'revision':b['configRevision']},ok=False)
        self.assertIn('降智目标分组不存在',bad['error']['message'])
        self.config(autoMoveGroup=False,targetGroupId='group-degraded')
        self.host.memberships=['group-test','group-other'];self.host.enabled=False
        self.assertTrue(self.host.request('api/move-degraded',{'accountId':'acct-test'})['moved'])
        self.assertEqual(self.host.memberships,['group-degraded'])
        self.assertEqual(self.host.updates[-1],{'accountIds':['acct-test'],'groupIds':['group-degraded']})
        self.assertFalse(self.host.enabled)
        updates=len(self.host.updates)
        self.assertFalse(self.host.request('api/move-degraded',{'accountId':'acct-test'})['moved'])
        self.assertEqual(len(self.host.updates),updates)

    def test_target_mismatch_rule(self):
        b=self.host.request('api/bootstrap');c=b['config'];c.update(keyId='key-test',degradeRule='target_mismatch',degradedModels=[])
        bad=self.host.request('api/config',{'config':c,'revision':b['configRevision']},ok=False)
        self.assertIn('不在库中',bad['error']['message'])
        self.config(degradeRule='target_mismatch',degradedModels=[],aliases={'gpt-6.1-sol':'gpt-6-sol'},lowConfidencePercent=0,degradedPercent=0)
        identity=self.submit();self.host.tick()
        report=self.host.request('api/report?id='+identity)
        top=report['rounds'][0]['score']['prediction']
        self.assertEqual(report['verdict'],'no_match' if top=='gpt-6-sol' else 'degraded',top)
        self.assertEqual(report['config']['degradeRule'],'target_mismatch')
    def test_identity_change_stops_samples(self):
        self.config(autoDisable=True,lowConfidencePercent=100,degradedPercent=100);identity=self.submit();self.host.tick();self.host.identity='changed';self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'failed');self.assertEqual(len(self.host.executions),1);self.assertEqual(self.host.disable_calls,0)
    def test_three_round_confirmation_and_disable_retry(self):
        models=[m['id'] for m in json.loads(self.host.bank)['models']]
        self.config(autoDisable=True,degradedModels=models,lowConfidencePercent=0,degradedPercent=0,confirmationRounds=3)
        identity=self.submit();self.host.tick(2);self.host.fail_disable=True;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['verdict'],'degraded');self.assertEqual(len(report['rounds']),3);self.assertEqual(self.host.disable_calls,0)
        self.assertEqual(report['disableState'],'failed')
        self.host.fail_disable=False;self.host.request('api/retry-disable',{'id':identity});self.assertEqual(self.host.disable_calls,1);self.assertEqual(len(self.host.executions),3)
    def plan(self, name, group, priority=0, **detection):
        config=self.host.request('api/bootstrap')['config']
        schedule=config['schedule']
        schedule.update(enabled=True,filter={'groups':[group]})
        plan=dict(id=name,name=name,priority=priority,schedule=schedule)
        if detection: plan['detection']=dict(keyId='key-test',retryDelaySeconds=0,**detection) # legacy fixture
        return plan

    def run_plan(self,name,request='test'):
        revision=self.host.request('api/bootstrap')['configRevision']
        return self.host.request('api/schedules/run',dict(id=name,revision=revision,requestId=request))

    def test_multi_plan_priority_dedup_and_snapshot(self):
        low=self.plan('low','group-test')
        high=self.plan('high','group-test',1)
        low['schedule']['intervalMinutes']=60
        self.config(schedules=[low,high],detectionMethod='audio',failureRetries=1,maxConcurrency=1)
        self.host.close()
        state=self.host.state
        control=state['control','main']['value']
        for status in control['scheduleStates'].values():status['nextDue']=1
        self.host=Host(state=state);self.addCleanup(self.host.close)
        self.host.tick()
        status=self.host.request('api/jobs')
        self.assertEqual(len(status['jobs']),1)
        self.assertEqual(status['jobs'][0]['plan']['id'],'high')
        self.assertEqual(status['scheduleStates']['low']['overlap'],1)
        self.assertEqual(status['scheduleStates']['high']['submitted'],1)
        self.assertEqual(self.host.executions[0][0]['model'],'gpt-6.3-astra')
        audio_url=self.host.executions[0][1]['input'][0]['content'][0]['audio_url']
        with wave.open(io.BytesIO(base64.b64decode(audio_url.split(',',1)[1]))) as clip:
            self.assertEqual(clip.getparams()[:4],(1,1,8000,80))
        due=status['scheduleStates']['high']['nextDue']
        low['schedule']['intervalMinutes']=120
        high['name']='renamed'
        self.config(schedules=[low,high])
        self.assertEqual(self.host.request('api/progress')['scheduleStates']['high']['nextDue'],due)
        self.config(schedules=[],failureRetries=7)
        report=self.host.request('api/report?id='+status['jobs'][0]['id'])
        self.assertNotIn('schedules',report['config'])
        self.assertEqual(report['config']['failureRetries'],1)
        self.assertNotIn('audioProbe',report['config'])
        self.assertEqual(report['plan']['name'],'high')
        self.assertIsNone(self.host.request('api/jobs')['nextDue'])

    def test_multi_plan_shared_parallel_limit(self):
        self.host.additional_accounts=[
            dict(id='other-'+str(i),name='other',provider='openai',enabled=True,status='normal',
                 groups=[dict(id=g,name=g)]) for i,g in enumerate(['group-test','group-degraded','group-degraded'])]
        a=self.plan('first','group-test')
        b=self.plan('second','group-degraded')
        self.config(schedules=[a,b],maxConcurrency=2)
        self.assertEqual(self.run_plan('first')['submitted'],2)
        self.assertEqual(self.run_plan('second')['submitted'],2)
        self.host.model_response_delay=0.35
        self.host.tick(2)
        reports=[self.host.request('api/report?id='+j['id']) for j in self.host.request('api/jobs')['jobs']]
        self.assertEqual(len(reports),4)
        first=[r for r in reports if r['plan']['id']=='first']
        self.assertEqual(len(first),2)
        self.assertEqual(len(self.host.executions),4)
        self.assertTrue(all(r['config']['maxConcurrency']==2 for r in reports))
        self.assertLessEqual(max(r['attempts'][0]['diagnostics']['elapsedMs'] for r in reports),2000)

    def test_multi_plan_shared_target_validation(self):
        a=self.plan('first','group-test')
        b=self.plan('second','group-test')
        self.config(schedules=[a,b],autoMoveGroup=True,targetGroupId='group-degraded')
        self.host.close()
        state=self.host.state
        for runtime in state['control','main']['value']['scheduleStates'].values():runtime['nextDue']=1
        self.host=Host(state=state);self.addCleanup(self.host.close)
        self.host.groups=[g for g in self.host.groups if g['id']!='group-degraded']
        self.host.tick()
        status=self.host.request('api/jobs')
        self.assertIn('不存在',status['scheduleStates']['first']['error'])
        self.assertIn('不存在',status['scheduleStates']['second']['error'])
        self.assertFalse(status['jobs'])

    def test_multi_plan_restore_requires_positive_result_and_opt_in(self):
        plan=self.plan('check','group-test')
        self.config(schedules=[plan],detectionMethod='audio',normalGroupId='group-degraded',failureRetries=0)
        self.run_plan('check')
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                return model_events({'type':'error','error':{'code':'audio_too_short'}},end=True)
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick()
        self.assertEqual(self.host.request('api/jobs')['jobs'][0]['verdict'],'no_match')
        self.normal_group_setup()
        self.config(schedules=[plan],moveBeforeDetection=True,pendingGroupId='pending',autoRestore=True)
        self.host.fail_model=True
        self.run_plan('check','failed')
        self.host.tick()
        self.assertEqual(self.host.request('api/jobs')['jobs'][0]['status'],'failed')
        self.assertEqual(self.host.move_calls,1)
        self.assertEqual(self.host.memberships,['pending'])

    def test_multi_plan_group_cycle_and_manual_clock(self):
        normal=self.plan('normal','group-test')
        normal['schedule']['intervalMinutes']=60
        recovery=self.plan('recovery','group-degraded')
        self.normal_group_setup()
        self.config(schedules=[normal,recovery],moveBeforeDetection=True,pendingGroupId='pending',autoRestore=True,detectionMethod='audio',autoMoveGroup=True,targetGroupId='group-degraded',normalGroupId='group-test')
        due=self.host.request('api/jobs')['nextDue']
        original=self.host.callback
        def callback(method,p,body):
            if method!='host.model.stream_read':return original(method,p,body)
            if len(self.host.executions)==1:
                return model_events({'type':'response.failed','response':{'error':{'message':'Audio input is not supported by this model.','code':'invalid_value','param':'input','type':'invalid_request_error'}}},end=True)
            return model_events({'type':'error','error':{'code':'audio_too_short'}},end=True)
        self.host.callback=callback
        self.assertEqual(self.run_plan('normal')['submitted'],1)
        self.assertEqual(self.run_plan('normal','other')['busy'],1)
        self.host.tick(2)
        self.assertEqual(self.host.memberships,['group-degraded'])
        self.assertEqual(self.run_plan('normal','again')['matched'],0)
        self.assertEqual(self.run_plan('recovery')['submitted'],1)
        self.host.tick(2)
        self.assertEqual(self.host.memberships,['group-test'])
        self.assertEqual(self.host.request('api/jobs')['nextDue'],due)
        self.assertEqual([u['groupIds'] for u in self.host.updates],[['pending'],['group-degraded'],['pending'],['group-test']])
        self.assertEqual(self.host.disable_calls,0)

    def test_multi_plan_restore_guards_and_validation(self):
        p=self.plan('recover','group-test')
        self.normal_group_setup()
        self.config(schedules=[p],moveBeforeDetection=True,pendingGroupId='pending',autoRestore=True,detectionMethod='audio',normalGroupId='group-degraded')
        self.run_plan('recover')
        self.host.memberships=[]
        original=self.host.callback
        def callback(method,params,body):
            if method=='host.model.stream_read':
                return model_events({'type':'error','error':{'code':'audio_too_short'}},end=True)
            return original(method,params,body)
        self.host.callback=callback
        self.host.tick(2)
        j=self.host.request('api/jobs')['jobs'][0]
        self.assertEqual(j['status'],'failed')
        self.assertIn('分组已变化',j['message'])
        self.assertFalse(self.host.executions)
        self.assertEqual(self.host.move_calls,0)
        for plans in ([p,p],[dict(p,name=' ')],[dict(p,schedule=dict(p['schedule'],timezone='bad'))]):
            self.host.request('api/config/preview',{'config':dict(keyId='key-test',normalGroupId='group-test',schedules=plans)},ok=False)
        self.host.request('api/config/preview',{'config':dict(keyId='key-test',schedules=[p],autoRestore=True)},ok=False)
        self.host.request('api/schedules/run',dict(id='recover',requestId='stale',revision=0),ok=False)

    def test_multi_plan_migrate_legacy_and_preserve_clock(self):
        cfg=self.config(failureRetries=7)
        cfg['schedule'].update(enabled=True,filter={'group':'group-test'})
        self.host.close()
        control=self.host.state['control','main']['value']
        control.update(config=cfg,nextDue=12345)
        control.pop('scheduleStates',None)
        self.host=Host(state=self.host.state);self.addCleanup(self.host.close)
        b=self.host.request('api/bootstrap')
        self.assertEqual(b['nextDue'],12345)
        self.assertEqual(b['scheduleStates']['legacy']['nextDue'],12345)
        plan=b['config']['schedules'][0]
        self.assertNotIn('detection',plan)
        self.assertEqual(b['config']['failureRetries'],7)
        self.assertNotIn('autoRestore',plan)
        self.assertEqual(plan['schedule']['filter']['group'],'group-test')
        self.assertEqual(self.host.request('api/config/preview',{'config':cfg})['config']['schedules'],[plan])

    def test_schedule_dynamic_scope_and_deduplication(self):
        c=self.config();c['schedule'].update({'enabled':True,'filter':{'plan':'plus','status':'normal','group':'group-test','keyword':'USER@'}})
        b=self.host.request('api/bootstrap');self.host.request('api/config',{'config':c,'revision':b['configRevision']})
        self.host.close();state=self.host.state;state[('control','main')]['value']['nextDue']=1
        self.host=Host(state=state);self.addCleanup(self.host.close);self.host.tick(2)
        jobs=self.host.request('api/jobs')['jobs'];self.assertEqual(len(jobs),1);self.assertEqual(jobs[0]['source'],'schedule')
    def test_schedule_filter_matches_multiple_plans_and_groups(self):
        accounts=[{'id':'acct-pro','name':'pro','provider':'openai','enabled':True,'status':'normal','planType':'pro','groups':[]},{'id':'acct-free','name':'free','provider':'openai','enabled':True,'status':'normal','planType':'free','groups':[]}]
        accounts.append(dict(accounts[0],id='acct-other',groups=[self.host.groups[1]]))
        self.host.additional_accounts=accounts
        c=self.config(triggerPlans=['free'],triggerGroups=['group-degraded'])
        c['schedule'].update(enabled=True,filter={'plans':['plus','pro'],'status':'normal','groups':['group-test','__ungrouped__']})
        b=self.host.request('api/bootstrap');self.host.request('api/config',{'config':c,'revision':b['configRevision']})
        self.host.close();state=self.host.state;state[('control','main')]['value']['nextDue']=1
        self.host=Host(state=state);self.host.additional_accounts=accounts;self.addCleanup(self.host.close);self.host.tick(2)
        jobs=self.host.request('api/jobs')['jobs']
        self.assertEqual({j['accountId'] for j in jobs},{'acct-test','acct-pro'})
        self.assertTrue(all(j['source']=='schedule' for j in jobs))
    def error_log(self,id,account='acct-test',source='model_request',**fields):
        entry={'id':id,'requestId':id,'kind':'model_request','accountId':account,'accountName':'test-account','accountEmail':'user@example.com',
               'clientStatusCode':None,'upstreamStatusCode':None,'providerErrorCode':'server_is_overloaded','requestKind':None,'subagentKind':None,
               'message':'OpenAI upstream failure: kind=upstream_capacity_unavailable, status=503','metadata':{'source':source}}
        entry.update(fields);self.host.error_logs.append(entry);return entry
    def test_shared_pending_group_and_restore_all_sources(self):
        self.check_shared_restore(False)

    def test_restore_original_all_sources(self):
        self.check_shared_restore(True)

    def check_shared_restore(self,restore_original):
        self.normal_group_setup()
        groups=['group-test','group-extra'] if restore_original else ['group-test']
        self.host.memberships=groups.copy()
        self.config(schedules=[self.plan('routine','group-test')],passive=dict(enabled=True),
                    moveBeforeDetection=True,pendingGroupId='pending',autoRestore=True,restoreOriginal=restore_original,
                    normalGroupId='' if restore_original else 'group-test',triggerCooldownMinutes=0,detectionMethod='top_p')
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                self.assertEqual(self.host.memberships,['pending'])
                return model_events({'type':'response.completed','response':{'top_p':1}},end=True)
            return original(method,p,body)
        self.host.callback=callback
        for source in ('manual','schedule','passive','error_code'):
            if source=='manual': self.submit()
            if source=='schedule': self.run_plan('routine')
            if source=='passive': self.passive_sample('passive')
            if source=='error_code': self.error_log('log')
            self.host.tick(2)
            j=next(j for j in self.host.request('api/jobs')['jobs'] if j['source']==source)
            self.assertTrue(j['triggerGroupVerified'])
            self.assertEqual((j['verdict'],j['groupState']),('no_match','moved'))
            self.assertEqual(self.host.memberships,groups)
        self.assertEqual([u['groupIds'] for u in self.host.updates],[['pending'],groups]*4)

    def test_legacy_log_pending_group_requires_opt_in_on_upgrade(self):
        c=self.config(normalGroupId='group-test',skipDetectConfirm=True)
        c.update(triggerPendingGroupId='group-degraded',triggerAutoRestore=True)
        preview=self.host.request('api/config/preview',dict(config=c))['config']
        self.host.close()
        state=self.host.state
        state['control','main']['value']['config']=c
        self.host=Host(state=state);self.addCleanup(self.host.close)
        migrated=self.host.request('api/bootstrap')['config']
        self.assertEqual(migrated,preview)
        self.assertTrue(migrated['skipDetectConfirm'])
        self.assertTrue(migrated['reviewTestGroup'])
        self.assertEqual(migrated['pendingGroupId'],'group-degraded')
        self.assertFalse(migrated.get('moveBeforeDetection') or migrated.get('autoRestore'))
        self.assertNotIn('triggerPendingGroupId',migrated)
        self.error_log('old-rule')
        self.host.tick(2)
        self.assertFalse(self.host.move_calls)
        self.assertTrue(self.host.executions)

    def test_request_log_moves_before_probe_and_then_applies_degraded_rule(self):
        self.host.groups.append({'id':'pending','name':'待测试'})
        self.confirmed_config(moveBeforeDetection=True,pendingGroupId='pending',triggerGroups=['group-test'],
                              autoRestore=True,normalGroupId='group-test',
                              autoMoveGroup=True,targetGroupId='group-degraded')
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.execute_stream':
                self.assertEqual(self.host.memberships,['pending'])
            return original(method,p,body)
        self.host.callback=callback
        self.error_log('overload')
        self.host.tick(2)
        job=self.host.request('api/jobs')['jobs'][0]
        self.assertTrue(job['triggerGroupVerified'])
        self.assertEqual(job['groupState'],'moved')
        self.assertEqual([u['groupIds'] for u in self.host.updates],[['pending'],['group-degraded']])
        self.assertTrue(self.host.enabled)
    def run_restore_check(self, on_probe=None, **options):
        self.host.groups.append({'id':'pending','name':'待测试'})
        cfg=dict(moveBeforeDetection=True,pendingGroupId='pending',normalGroupId='group-test',autoRestore=True,
                 requestModel='gpt-5.6-luna',degradedModels=['gpt-5.6-luna'])
        self.config(**(cfg | options))
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.execute_stream' and on_probe:
                on_probe()
            return original(method,p,body)
        self.host.callback=callback
        self.error_log('restore')
        self.host.tick(2)
        return self.host.request('api/jobs')['jobs'][0]
    def test_request_log_restore_normal(self):
        job=self.run_restore_check()
        self.assertEqual(job['verdict'],'no_match')
        self.assertEqual(job['message'],'未降智；已移回正常分组')
        self.assertEqual([u['groupIds'] for u in self.host.updates],[['pending'],['group-test']])
    def test_request_log_restore_inconclusive(self):
        job=self.run_restore_check(lowConfidencePercent=100,degradedPercent=100,lowConfidenceRetries=0)
        self.assertEqual(job['verdict'],'inconclusive')
        self.assertEqual(self.host.memberships,['pending'])
    def test_request_log_restore_off(self):
        job=self.run_restore_check(autoRestore=False)
        self.assertEqual(job['verdict'],'no_match')
        self.assertEqual(self.host.memberships,['pending'])
    def test_request_log_restore_external_change(self):
        job=self.run_restore_check(lambda: setattr(self.host,'memberships',['group-degraded']))
        self.assertEqual(job['groupState'],'failed')
        self.assertEqual(self.host.memberships,['group-degraded'])
    def test_request_log_restore_retry(self):
        job=self.run_restore_check(lambda: setattr(self.host,'ignore_move',True))
        self.assertEqual(job['groupState'],'failed')
        self.assertEqual(self.host.memberships,['pending'])
        self.host.ignore_move=False
        self.host.request('api/retry-group',{'id':job['id']})
        self.assertEqual(self.host.memberships,['group-test'])
        self.assertEqual(len(self.host.executions),1)
    def test_request_log_restore_validation(self):
        b=self.host.request('api/bootstrap')
        self.assertFalse(b['config'].get('autoRestore'))
        b['config'].update(moveBeforeDetection=True,pendingGroupId='group-test',normalGroupId='group-test',autoRestore=True)
        bad=self.host.request('api/config',{'config':b['config'],'revision':b['configRevision']},ok=False)
        self.assertIn('自动移回',bad['error']['message'])
    def test_request_log_failed_group_verification_blocks_probe(self):
        self.config(triggerErrorCodes=[503],moveBeforeDetection=True,pendingGroupId='group-degraded')
        self.host.ignore_move=True
        self.error_log('failed-move',upstreamStatusCode=503)
        self.host.tick(2)
        job=self.host.request('api/jobs')['jobs'][0]
        self.assertEqual(job['status'],'failed')
        self.assertIn('检测前移组失败',job['message'])
        self.assertFalse(job['triggerGroupVerified'])
        self.assertEqual(self.host.executions,[])
        self.assertEqual(self.host.move_calls,1)
    def test_request_log_pending_group_validation_and_manual_scope(self):
        b=self.host.request('api/bootstrap')
        self.assertFalse(b['config'].get('pendingGroupId'))
        b['config'].update(moveBeforeDetection=True,pendingGroupId='missing')
        bad=self.host.request('api/config',{'config':b['config'],'revision':b['configRevision']},ok=False)
        self.assertIn('待测试分组不存在',bad['error']['message'])
        self.config(moveBeforeDetection=True,pendingGroupId='group-degraded')
        self.submit()
        self.host.tick()
        self.assertTrue(self.host.executions)
        self.assertEqual(self.host.move_calls,1)
        self.assertEqual(self.host.memberships,['group-degraded'])
    def test_request_log_filters_by_plan_and_group_before_queueing(self):
        self.config(triggerErrorCodes=[503],triggerPlans=['plus','PRO'],triggerGroups=['group-test','__ungrouped__'])
        self.host.memberships=['group-degraded','group-test']
        pro={'id':'acct-pro','name':'pro','provider':'openai','enabled':True,'status':'normal','planType':'pro','groups':[]}
        self.host.additional_accounts=[pro,dict(pro,id='acct-free',planType='free'),dict(pro,id='acct-other',groups=[self.host.groups[1]])]
        for account in ['acct-test','acct-pro','acct-free','acct-other']:
            self.error_log('log-'+account,account=account,upstreamStatusCode=503)
        self.host.tick()
        result=self.host.request('api/jobs')
        self.assertEqual({j['accountId'] for j in result['jobs']},{'acct-test','acct-pro'})
        self.assertEqual(result['errorTrigger']['matchedTotal'],2)
        # Widening the scope does not replay excluded entries.
        self.config(triggerPlans=[],triggerGroups=[])
        self.host.tick()
        self.assertEqual(self.host.request('api/jobs')['errorTrigger']['matchedTotal'],2)
        self.error_log('log-new',account='acct-free',upstreamStatusCode=503)
        self.host.tick()
        self.assertEqual(self.host.request('api/jobs')['errorTrigger']['matchedTotal'],3)
    def test_removed_ws_trigger_ignores_legacy_events_and_settings(self):
        self.config(triggerErrorCodes=[],moveBeforeDetection=False,pendingGroupId='group-degraded',
                    passive=dict(enabled=True,plans=['plus']))
        state=self.host.state
        self.host.close()
        old=state['control','main']['value']['config']
        old['triggerWs']=dict(enabled=True,model='gpt-6.3-astra',topP=0.98,consecutive=1)
        self.host=Host(state=state)
        self.addCleanup(self.host.close)
        b=self.host.request('api/bootstrap')
        self.assertNotIn('triggerWs',b['config'])
        self.assertNotIn('ws',b['errorTrigger'])
        self.assertNotIn('wsObservedAt',b['errorTrigger'])
        self.assertTrue(b['config']['passive']['enabled'])
        preview=self.host.request('api/config/preview',dict(config=old))['config']
        self.assertNotIn('triggerWs',preview)
        self.assertEqual(preview['passive'],b['config']['passive'])
        event=dict(event_id='legacy-event',request_id='legacy',config_revision=1,operation='generate',
                   protocol='openai',provider='openai',attempt_index=1,sequence=1,payload_included=True,
                   requested_model='gpt-6.3-astra',account_id='acct-test',event_type='response.completed')
        self.host.call('observer.observe',{'event':'websocket_response','data':event},
                       raw({'type':'response.completed','response':{'top_p':0.98}}),stage='observation',timeout_ms=2000)
        self.host.tick()
        self.assertFalse(self.host.executions or self.host.updates)
        self.assertFalse(self.host.request('api/passive')['accounts'])
        self.assertTrue(self.passive_sample('current-ws')[0]['matched'])
        self.host.tick(2)
        self.assertEqual([job['source'] for job in self.host.request('api/jobs')['jobs']],['passive'])
        self.assertEqual(len(self.host.executions),1)
        self.assertFalse(self.host.updates)

    def test_request_error_log_triggers_immediate_check(self):
        # The reported case: the status exists only in the diagnostic message.
        self.config(triggerErrorCodes=[503])
        self.error_log('ops-1',source='ops_event',accountId=None)
        self.error_log('ops-1-account',source='ops_event')
        self.host.tick()
        jobs=[j for j in self.host.request('api/jobs')['jobs'] if j['source']=='error_code']
        self.assertEqual(len(jobs),1);self.assertEqual(jobs[0]['accountId'],'acct-test');self.assertEqual(jobs[0]['triggerCode'],503)
        report=self.host.request('api/report?id='+jobs[0]['id'])
        self.assertEqual(report['trigger']['code'],503);self.assertIn('upstream_capacity_unavailable',report['trigger']['message'])
        status=self.host.request('api/bootstrap')['errorTrigger']
        self.assertTrue(status['enabled']);self.assertEqual(status['matchedCode'],503);self.assertEqual(status['matchedTotal'],1);self.assertIsNone(status['error'])
        self.assertTrue(all('startTime' in q for q in self.host.error_log_queries))
        # Seen entries, cooldown, own probe failures and other codes never re-trigger.
        self.host.tick(2)
        self.error_log('later-503',upstreamStatusCode=503)
        self.error_log('own-probe',upstreamStatusCode=503,requestKind='plugin_bound_model',subagentKind='test')
        self.error_log('rate-limit',upstreamStatusCode=429,message='rate limited')
        self.host.tick(2)
        self.assertEqual(len([j for j in self.host.request('api/jobs')['jobs'] if j['source']=='error_code']),1)
    def test_request_error_log_accepts_symbolic_error_codes_and_http_statuses(self):
        code='server_is_overloaded'
        self.config(triggerErrorCodes=[503,code],triggerCooldownMinutes=0)
        self.error_log('own-overload',requestKind='plugin_bound_model',subagentKind='test',message='Overloaded')
        self.error_log('other-code',providerErrorCode='slow_down',message='Overloaded')
        self.host.tick()
        self.assertEqual(self.host.request('api/jobs')['jobs'],[])
        ws_failure={'clientTransport':'websocket','transport':'websocket','clientStatusCode':None,
                    'upstreamStatusCode':None,'message':'Our servers are currently overloaded.'}
        self.error_log('overload-attempt',source='ops_event',requestId='external-overload',
                       failureClass='upstream_capacity_unavailable',**ws_failure)
        self.error_log('external-overload',failureClass='upstream_unavailable',**ws_failure)
        self.host.tick()
        job=self.host.request('api/jobs')['jobs'][0]
        self.assertEqual(job['source'],'error_code')
        self.assertEqual(job['triggerCode'],code)
        self.assertEqual(self.host.request('api/report?id='+job['id'])['trigger']['code'],code)
        status=self.host.request('api/bootstrap')['errorTrigger']
        self.assertEqual(status['codes'],[503,code])
        self.assertEqual(status['matchedCode'],code)
        self.assertEqual(status['matchedTotal'],1)
        self.host.tick()
        self.assertEqual(len(self.host.request('api/jobs')['jobs']),1)

    def test_request_error_log_uses_code_from_saved_websocket_error(self):
        code='server_is_overloaded'
        self.assertEqual(self.config()['triggerErrorCodes'],[code])
        upstream={'type':'response.failed','response':{'error':{
            'code':code,'type':'service_unavailable_error','message':'Our servers are currently overloaded.',
        }}}
        self.error_log('ws-overload-detail',providerErrorCode=None,failureClass='upstream_unavailable',
                       result='failed',clientTransport='websocket',transport='websocket',
                       errorDetails=json.dumps({'upstream':json.dumps(upstream)}),
                       message='Our servers are currently overloaded.')
        self.host.tick()
        job=self.host.request('api/jobs')['jobs'][0]
        self.assertEqual(job['triggerCode'],code)
        self.assertEqual(self.host.request('api/bootstrap')['errorTrigger']['matchedCode'],code)

    def test_request_error_log_cooldown_and_failures(self):
        self.config(triggerErrorCodes=[503,429],triggerCooldownMinutes=0,lowConfidencePercent=0,degradedPercent=100)
        self.error_log('first',upstreamStatusCode=429,message='rate limited',accountId=None,accountName=None)
        self.host.tick(3)
        jobs=[j for j in self.host.request('api/jobs')['jobs'] if j['source']=='error_code']
        self.assertEqual([j['triggerCode'] for j in jobs],[429])  # matched by email
        self.assertNotIn(jobs[0]['status'],['queued','running'])
        own=self.host.request('api/report?id='+jobs[0]['id'])['attempts'][0]['requestId']
        self.error_log(own,upstreamStatusCode=503)  # a failed probe of this plugin by request ID
        self.error_log('second')
        self.host.tick()
        self.assertEqual(len([j for j in self.host.request('api/jobs')['jobs'] if j['source']=='error_code']),2)
        # Log-triggered work can be stopped as its own queue: a low-confidence
        # retest with a long delay keeps the triggered job active.
        self.config(triggerErrorCodes=[503,429],triggerCooldownMinutes=0,lowConfidencePercent=100,degradedPercent=100,lowConfidenceRetries=5,retryDelaySeconds=3600)
        self.error_log('third');self.host.tick()
        live=lambda:[j for j in self.host.request('api/jobs')['jobs'] if j['source']=='error_code' and j['status'] in ('queued','running')]
        self.assertEqual(len(live()),1)
        self.host.request('api/cancel',{'source':'manual'});self.assertEqual(len(live()),1)
        self.host.request('api/cancel',{'source':'error_code'});self.assertEqual(live(),[])
        self.host.request('api/cancel',{'source':'bogus'},ok=False)
        # An unreadable log is reported on the page and does not stop detection.
        self.host.fail_error_log=True;self.host.tick()
        self.assertIn('读取请求错误日志失败',self.host.request('api/bootstrap')['errorTrigger']['error'])
        self.host.fail_error_log=False;self.host.tick()
        self.assertIsNone(self.host.request('api/bootstrap')['errorTrigger']['error'])
        cfg=self.host.request('api/bootstrap');c=cfg['config'];c['triggerCooldownMinutes']=1441
        self.host.request('api/config',{'config':c,'revision':cfg['configRevision']},ok=False)
        # Re-enabling starts a fresh window instead of replaying the disabled period.
        self.assertIsNotNone(self.host.request('api/bootstrap')['errorTrigger']['since'])
        self.config(triggerErrorCodes=[]);self.assertFalse(self.host.request('api/bootstrap')['errorTrigger']['enabled'])
        self.config(triggerErrorCodes=[503]);status=self.host.request('api/bootstrap')['errorTrigger']
        self.assertTrue(status['enabled']);self.assertIsNone(status['since']);self.assertEqual(status['codes'],[503])
    def arm_due_schedule(self, **overrides):
        cfg=self.config(**overrides)
        cfg['schedule'].update(enabled=True,scope='ids',accountIds=['acct-test'])
        b=self.host.request('api/bootstrap')
        self.host.request('api/config',{'config':cfg,'revision':b['configRevision']})
        self.host.close();state=self.host.state;model_like=self.host.model_like
        state[('control','main')]['value']['nextDue']=1
        self.host=Host(state=state);self.host.model_like=model_like;self.addCleanup(self.host.close)
        self.host.request('api/banks/builtin',{})

    def test_manual_blocks_same_account_schedule_and_keeps_clock(self):
        self.arm_due_schedule()
        body={'accountIds':['acct-test'],'requestId':'schedule-1'}
        manual=self.host.request('api/submit',body)['submitted'][0]
        self.assertEqual(self.host.request('api/jobs')['nextDue'],1)
        self.assertFalse(self.host.request('api/submit',dict(body,requestId='duplicate'))['submitted'])
        self.host.tick()
        snapshot=self.host.request('api/jobs')
        self.assertEqual([j['source'] for j in snapshot['jobs']],['manual'])
        self.assertEqual(snapshot['scheduleStates']['legacy']['busy'],1)
        self.assertEqual(self.host.request('api/submit',body)['submitted'],[manual])
        self.assertGreater(snapshot['nextDue'],1)

    def test_legacy_duplicate_waits_behind_older_retry(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        first=self.submit()
        self.host.close()
        state=self.host.state
        second='j-'+'f'*32
        state['jobs',second]=copy.deepcopy(state['jobs',first])
        state['jobs',second]['value'].update(id=second,source='schedule',
            plan=dict(id='legacy',name='old',autoRestore=False,originalGroups=['group-test']))
        state['control','main']['value']['jobIds'].append(second)
        state['jobs',first]['value']['nextAt']=int(time.time()*1000)+60000
        self.host=Host(state=state);self.addCleanup(self.host.close)
        self.host.tick()
        self.assertFalse(self.host.executions)
        self.assertFalse(self.host.request('api/progress')['dispatchReady'])
        self.host.request('api/cancel',dict(id=first))
        self.host.tick()
        self.assertEqual(len(self.host.executions),1)
        self.assertEqual(self.host.request('api/report?id='+second)['status'],'completed')

    def test_click_during_probe_is_not_replayed_after_lock_release(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        self.submit()
        original=self.host.callback
        clicks=[]
        def callback(method,p,body):
            if method=='host.model.stream_read' and not clicks:
                clicks.append(self.host.start_call('management.handle',
                    dict(method='POST',path='api/submit',query='',content_type='application/json',headers=[]),
                    raw(dict(accountIds=['acct-test'],requestId='during-probe'))))
                self.host.callback_response_delay=0.1
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick()
        status,body=self.host.finish_call(clicks[0],'management.handle')
        self.assertEqual(status['status'],200)
        self.assertEqual(json.loads(body)['submitted'],[])
        self.assertEqual(len(self.host.request('api/jobs')['jobs']),1)

    def test_passive_hit_during_plan_consumed_after_dispatch(self):
        plan=self.plan('cycle','group-test')
        self.config(schedules=[plan],passive=dict(enabled=True),triggerCooldownMinutes=0,lowConfidencePercent=0)
        self.run_plan('cycle')
        self.assertTrue(self.passive_sample('during-schedule')[0]['matched'])
        self.host.request('api/dispatch',{})
        self.host.tick()
        self.assertEqual([j['source'] for j in self.host.request('api/jobs')['jobs']],['schedule'])
        self.passive_sample('after-schedule')
        self.host.tick()
        self.assertEqual(len(self.host.executions),2)

    def test_passive_log_schedule_overlap_and_immediate_rechecks(self):
        self.arm_due_schedule(passive=dict(enabled=True),detectionMethod='top_p',
                              autoMoveGroup=True,targetGroupId='group-degraded',triggerCooldownMinutes=30)
        self.passive_sample('simultaneous')
        self.error_log('overlap')
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                return model_events({'type':'response.completed','response':{'top_p':0.98}},end=True)
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick(2)
        snapshot=self.host.request('api/jobs')
        self.assertEqual(snapshot['scheduleStates']['legacy']['busy'],1)
        self.assertEqual([(j['source'],j['groupState']) for j in snapshot['jobs']],[('passive','moved')])
        self.assertEqual((len(self.host.executions),self.host.move_calls),(1,1))
        self.assertEqual(self.run_plan('legacy')['submitted'],1)
        self.host.tick(2)
        self.submit()
        self.host.tick(2)
        self.passive_sample('cooldown')
        self.error_log('cooldown-log')
        self.host.tick()
        jobs=self.host.request('api/jobs')['jobs']
        self.assertEqual(sorted(j['source'] for j in jobs),['manual','passive','schedule'])
        self.assertEqual((len(self.host.executions),self.host.move_calls),(3,1))

    def test_legacy_plan_review_and_global_actions(self):
        plan=self.plan('old','group-test',autoMoveGroup=True,targetGroupId='group-degraded',detectionMethod='audio')
        plan['autoRestore']=True
        config=self.config(detectionMethod='top_p',autoMoveGroup=False,normalGroupId='group-test')
        old=dict(config,schedules=[plan])
        preview=self.host.request('api/config/preview',dict(config=old))['config']
        self.assertTrue(preview['reviewScheduleActions'])
        self.assertNotIn('autoRestore',preview['schedules'][0])
        self.assertTrue(preview['reviewTestGroup'])
        self.assertNotIn('detection',preview['schedules'][0])
        self.assertFalse(preview['autoMoveGroup'])
        self.host.close()
        state=self.host.state
        state['control','main']['value']['config']=old
        self.host=Host(state=state);self.addCleanup(self.host.close)
        self.assertEqual(self.host.request('api/bootstrap')['config'],preview)
        self.assertEqual(self.run_plan('old')['submitted'],1)
        job=self.host.request('api/jobs')['jobs'][0]
        snapshot=self.host.request('api/report?id='+job['id'])['config']
        self.assertEqual(snapshot['detectionMethod'],'top_p')
        self.assertFalse(snapshot['autoMoveGroup'])
        self.config(reviewScheduleActions=False)
        self.assertNotIn('reviewScheduleActions',self.host.request('api/bootstrap')['config'])
        self.assertFalse(snapshot.get('autoRestore'))

    def submit_other(self, request='other'):
        self.host.additional_accounts=[dict(id='other',name='other',provider='openai',enabled=True,status='normal',groups=[])]
        return self.host.request('api/submit',dict(accountIds=['other'],requestId=request))['submitted'][0]

    def test_schedule_blocks_only_busy_account_in_manual_batch(self):
        self.arm_due_schedule(lowConfidencePercent=100,degradedPercent=100,lowConfidenceRetries=3)
        self.host.tick()
        self.host.additional_accounts=[dict(id='other',name='other',provider='openai',enabled=True,status='normal',groups=[])]
        submitted=self.host.request('api/submit',dict(accountIds=['acct-test','other'],requestId='manual'))['submitted']
        self.assertEqual(len(submitted),1)
        self.assertEqual(self.host.request('api/report?id='+submitted[0])['accountId'],'other')
        self.assertEqual(len(self.host.request('api/jobs')['jobs']),2)

    def test_source_scoped_cancel_keeps_other_queue_and_schedule(self):
        self.arm_due_schedule(lowConfidencePercent=100,degradedPercent=100,lowConfidenceRetries=3)
        manual=self.submit_other();self.host.tick()
        jobs=self.host.request('api/jobs');due=jobs['nextDue']
        scheduled=next(j['id'] for j in jobs['jobs'] if j['source']=='schedule')
        scheduled_status=self.host.request('api/report?id='+scheduled)['status']
        self.assertIn(scheduled_status,('queued','running'))
        self.host.request('api/cancel',{'source':'invalid'},ok=False)
        self.host.request('api/cancel',{'source':'manual'})
        self.assertEqual(self.host.request('api/report?id='+manual)['status'],'cancelled')
        self.assertEqual(self.host.request('api/report?id='+scheduled)['status'],scheduled_status)
        other=self.submit_other('another-manual')
        self.host.request('api/cancel',{'source':'schedule'})
        self.assertEqual(self.host.request('api/report?id='+scheduled)['status'],'cancelled')
        self.assertEqual(self.host.request('api/report?id='+other)['status'],'queued')
        self.assertEqual(self.host.request('api/jobs')['nextDue'],due)

    def test_source_cancel_during_probe_does_not_cancel_other_source(self):
        self.arm_due_schedule(lowConfidencePercent=0,degradedPercent=100)
        self.host.tick();scheduled=self.host.request('api/jobs')['jobs'][0]['id']
        manual=self.submit_other();original=self.host.callback;observed=[]
        def callback(method,p,body):
            if method=='host.model.stream_read' and not observed:
                observed.append(True)
                self.host.request('api/cancel',{'source':'manual'})
                jobs=self.host.request('api/progress')['jobs']
                auto=next(j for j in jobs if j['id']==scheduled)
                self.assertNotEqual(auto.get('progress',{}).get('stage'),'cancelling')
            return original(method,p,body)
        self.host.callback=callback;self.host.tick(2)
        self.assertTrue(observed)
        self.assertEqual(self.host.request('api/report?id='+manual)['status'],'cancelled')
        self.assertEqual(self.host.request('api/report?id='+scheduled)['status'],'completed')

    def test_partial_update_keeps_active_and_cleans_on_restart(self):
        self.config();old=self.host.request('api/bootstrap')['banks']['active']['hash'];mutate_bank(self.host,built_at='new-build')
        self.host.request('api/banks/check',{});self.host.fail_put=lambda key,value:key[0]=='banks'
        self.host.request('api/banks/apply',{},ok=False);self.assertEqual(self.host.request('api/bootstrap')['banks']['active']['hash'],old)
    def test_update_survives_restart_and_is_used_by_new_tasks(self):
        self.config();mutate_bank(self.host,built_at='new-build');self.host.request('api/banks/check',{})
        updated=self.host.request('api/banks/apply',{})['active']['hash'];state=self.host.state;self.host.close()
        self.host=Host(state=state);self.addCleanup(self.host.close);self.assertEqual(self.host.request('api/bootstrap')['banks']['active']['hash'],updated)
        identity=self.submit();self.host.tick();self.assertEqual(self.host.request('api/report?id='+identity)['bankHash'],updated)
    def test_uncertain_probe_storage_failure_never_replays(self):
        self.config();identity=self.submit()
        self.host.fail_put=lambda key,value:key[0]=='jobs' and bool(value.get('pendingOutcome'))
        with self.assertRaises(AssertionError):self.host.tick()
        self.host.fail_put=None;self.host.tick()
        report=self.host.request('api/report?id='+identity);self.assertEqual(report['status'],'interrupted');self.assertEqual(len(self.host.executions),1)

    def test_busy_click_before_slow_lease_read(self):
        self.config(lowConfidencePercent=0,degradedPercent=100,schedules=[self.plan('now','group-test')])
        self.submit()
        h=self.host
        revision=h.request('api/bootstrap')['configRevision']
        original=h.callback
        clicks=[]
        delayed=False
        def callback(method,p,body):
            nonlocal delayed
            if method=='host.model.stream_read' and not clicks:
                for path,payload in [
                    ('api/submit',dict(accountIds=['acct-test'],requestId='new')),
                    ('api/schedules/run',dict(id='now',requestId='run',revision=revision)),
                ]:
                    clicks.append(h.start_call('management.handle',dict(method='POST',path=path,
                        query='',content_type='application/json',headers=[]),raw(payload)))
                h.callback_response_delay=0.05
            if method=='host.state.get' and p['key']=='queue-writer-v1' and clicks and not delayed:
                # Let the original probe complete while the clicks wait on the lease.
                delayed=True
                h.callback_response_delay=0.45
            return original(method,p,body)
        h.callback=callback
        h.tick()
        self.assertTrue(delayed)
        results=[]
        for click in clicks:
            status,body=h.finish_call(click,'management.handle')
            self.assertEqual(status['status'],200)
            results.append(json.loads(body))
        self.assertEqual(results[0]['submitted'],[])
        self.assertEqual((results[1]['busy'],results[1]['submitted']),(1,0))
        h.tick()
        self.assertEqual(len(h.executions),1)

    def test_cached_peer_skips_deleted_row_then_repairs_index_on_bootstrap(self):
        self.config()
        identity=self.submit()
        self.host.request('api/cancel',dict(id=identity))
        peer=Host(state=self.host.state)
        self.addCleanup(peer.close)
        self.assertEqual(peer.request('api/jobs')['jobs'][0]['status'],'cancelled')
        self.host.fail_put=lambda key,value:key==('control','main')
        self.host.request('api/delete',dict(id=identity),ok=False)
        before=copy.deepcopy(self.host.state)
        self.assertNotIn(('jobs',identity),before)
        self.assertEqual(before['control','main']['value']['jobIds'],[identity])
        self.assertEqual(peer.request('api/jobs')['jobs'],[])
        self.assertEqual(self.host.state,before)
        self.assertEqual(peer.request('api/bootstrap')['jobs'],[])
        self.assertEqual(self.host.state['control','main']['value']['jobIds'],[])
        self.assertFalse(peer.executions)

    def test_peer_bootstrap_leaves_live_submission_journal_alone(self):
        self.config()
        peer=Host(state=self.host.state)
        self.addCleanup(peer.close)
        original=self.host.callback
        observed=[]
        def callback(method,p,body):
            result=original(method,p,body)
            if method=='host.state.put' and p['key']=='main' and p['value'].get('inserting'):
                before=copy.deepcopy(self.host.state)
                observed.append(peer.request('api/bootstrap')['jobs'])
                self.assertEqual(self.host.state,before)
            return result
        self.host.callback=callback
        identity=self.submit()
        self.assertEqual(observed,[[]])
        self.assertEqual(peer.request('api/bootstrap')['jobs'][0]['id'],identity)
        self.assertFalse(peer.executions)

    def test_peer_can_resubmit_after_another_writer_completed_job(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        first=self.submit()
        peer=Host(state=self.host.state)
        self.addCleanup(peer.close)
        peer.tick(2)
        self.assertEqual(self.host.request('api/report?id='+first)['status'],'completed')
        submitted=self.host.request('api/submit',dict(accountIds=['acct-test'],requestId='again'))['submitted']
        self.assertEqual(len(submitted),1)
        self.assertNotIn(first,submitted)

    def test_cached_progress_sees_peer_submission(self):
        self.config()
        first=self.host.request('api/progress')
        peer=Host(state=self.host.state)
        self.addCleanup(peer.close)
        ids=peer.request('api/submit',{'accountIds':['acct-test'],'requestId':'peer'})['submitted']
        delta=self.host.request('api/progress?delta=1&since='+first['revision'])
        self.assertTrue(delta['changed'])
        self.assertEqual([j['id'] for j in delta['jobs']],ids)
        self.host.tick()
        self.assertEqual(peer.request('api/jobs')['jobs'][0]['status'],'completed')

    def test_peer_progress_and_maintenance(self):
        self.config()
        peer=Host(state=self.host.state)
        self.addCleanup(peer.close)
        before=copy.deepcopy(self.host.state)
        self.assertEqual(peer.request('api/progress')['jobs'],[])
        self.assertEqual(self.host.state,before)
        identity=self.submit()
        self.assertEqual([j['id'] for j in peer.request('api/jobs')['jobs']],[identity])
        peer.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'completed')
        self.assertEqual(self.submit(),identity)
        self.host.tick()
        self.assertFalse(self.host.executions)

    def test_peer_cannot_recover_live_probe(self):
        self.config()
        identity=self.submit()
        peer=Host(state=self.host.state)
        self.addCleanup(peer.close)
        original=self.host.callback
        seen=[]
        def callback(method,p,body):
            if method=='host.model.stream_read' and not seen:
                seen.append(peer.request('api/report?id='+identity)['status'])
                peer.request('api/submit',{'accountIds':['acct-test'],'requestId':'peer'},ok=False)
            return original(method,p,body)
        self.host.callback=callback
        self.host.tick()
        self.assertEqual(seen,['running'])
        self.assertEqual(peer.request('api/report?id='+identity)['status'],'completed')
        self.assertFalse(peer.executions)

    def test_progress_and_cancel_do_not_wait_for_probe_lock(self):
        self.config();identity=self.submit();original=self.host.callback;observed=[]
        def callback(method,p,body):
            if method=='host.model.stream_read':
                started=time.monotonic()
                progress=self.host.request('api/progress')
                report=self.host.request('api/report?id='+identity)
                observed.append(time.monotonic()-started)
                self.assertEqual(progress['jobs'][0]['progress']['stage'],'waiting_response')
                self.assertEqual(report['status'],'running')
                self.host.request('api/cancel',{'id':identity})
            return original(method,p,body)
        self.host.callback=callback;self.host.tick()
        self.assertTrue(observed);self.assertLess(observed[0],1)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'cancelled');self.assertFalse(report['pendingProbe'])
        self.assertEqual(len(self.host.executions),1);self.assertEqual(self.host.closes,1)

    def test_progress_revision_and_stream_updates(self):
        self.config(lowConfidencePercent=0,degradedPercent=100);identity=self.submit()
        first=self.host.request('api/progress');same=self.host.request('api/progress?since='+str(first['revision']))
        self.assertFalse(same['changed']);self.assertIsNone(same['jobs']);self.assertNotIn('banks',first)
        original=self.host.callback;chunks=[]
        def callback(method,p,body):
            if method=='host.model.stream_read' and not chunks:
                chunks.append(True)
                value={'type':'response.output_text.delta','delta':'12,34,'}
                event=raw({'wire':{'protocol':'openai','payload':{'kind':'json','event':None,'data':value}}})
                event=b'GPE2'+struct.pack('>III',len(event),0,0)+event
                return {'events':1,'end':False},b'HME1'+struct.pack('>II',1,len(event))+event
            if method=='host.model.stream_read':
                progress=self.host.request('api/progress')
                self.assertEqual(progress['jobs'][0]['progress']['stage'],'receiving')
                self.assertGreater(progress['jobs'][0]['progress']['detail']['receivedBytes'],0)
            return original(method,p,body)
        self.host.callback=callback;self.host.tick()
        after=self.host.request('api/progress?since='+str(first['revision']))
        self.assertTrue(after['changed']);self.assertEqual(after['jobs'][0]['status'],'completed')

    def test_waiting_retest_does_not_block_other_accounts(self):
        self.host.additional_accounts=[{'id':'acct-two','name':'second','provider':'openai','enabled':True,'status':'normal','groups':[]}]
        self.config(lowConfidencePercent=100,degradedPercent=100,retryDelaySeconds=60)
        ids=self.host.request('api/submit',{'accountIds':['acct-test','acct-two'],'requestId':'fair-queue'})['submitted']
        self.host.tick(2)
        # Within one callback the ready accounts are dispatched together, so
        # execution order is concurrent and not ordered by submission.
        self.assertEqual(sorted(p['account_id'] for p,_ in self.host.executions),['acct-test','acct-two'])
        for identity in ids:self.assertEqual(len(self.host.request('api/report?id='+identity)['rounds']),1)

    def test_parallel_wave_runs_accounts_together_in_one_callback(self):
        self.host.additional_accounts=[
            {'id':'acct-two','name':'second','provider':'openai','enabled':True,'status':'normal','groups':[]},
            {'id':'acct-three','name':'third','provider':'openai','enabled':True,'status':'normal','groups':[]}]
        self.assertEqual(self.host.request('api/bootstrap')['config']['maxConcurrency'],4)
        self.config(lowConfidencePercent=0,degradedPercent=100,maxConcurrency=3)
        ids=self.host.request('api/submit',{'accountIds':['acct-test','acct-two','acct-three'],'requestId':'parallel-wave'})['submitted']
        # A three-second upstream read: serial chains would spend about nine
        # seconds, an overlapped wave waits for one three-second window.
        self.host.model_read_delay=3
        started=time.monotonic();self.host.tick();elapsed=time.monotonic()-started
        self.host.model_read_delay=0
        self.assertLess(elapsed,7.2)
        self.assertEqual(len(self.host.executions),3)
        self.assertEqual(sorted(p['account_id'] for p,_ in self.host.executions),['acct-test','acct-three','acct-two'])
        for identity in ids:
            report=self.host.request('api/report?id='+identity)
            self.assertEqual(report['status'],'completed');self.assertEqual(len(report['rounds']),1)
            self.assertFalse(report['pendingProbe'])

    def test_parallel_wave_cancel_targets_single_job(self):
        self.host.additional_accounts=[{'id':'acct-two','name':'second','provider':'openai','enabled':True,'status':'normal','groups':[]}]
        self.config(lowConfidencePercent=0,degradedPercent=100,maxConcurrency=2)
        ids=self.host.request('api/submit',{'accountIds':['acct-test','acct-two'],'requestId':'parallel-cancel'})['submitted']
        original=self.host.callback;seen=[]
        def callback(method,p,body):
            if method=='host.model.stream_read' and not seen:
                seen.append(method)
                self.host.request('api/cancel',{'id':ids[1]})
            return original(method,p,body)
        self.host.callback=callback;self.host.model_read_delay=2;self.host.tick()
        self.host.model_read_delay=0
        self.assertTrue(seen)
        left=self.host.request('api/report?id='+ids[0]);right=self.host.request('api/report?id='+ids[1])
        self.assertEqual(left['status'],'completed');self.assertEqual(len(left['rounds']),1)
        self.assertEqual(right['status'],'cancelled')
        self.assertEqual(right['attempts'][0]['error'],'管理员取消检测')
        self.assertFalse(right['pendingProbe'])

    def test_sixteen_way_wave_finishes_near_deadline_with_slow_storage(self):
        ids=['acct-test']+[f'acct-{i}' for i in range(1,16)]
        self.host.additional_accounts=[{'id':i,'name':i,'provider':'openai','enabled':True,'status':'normal','groups':[]} for i in ids[1:]]
        self.config(lowConfidencePercent=0,degradedPercent=100,maxConcurrency=16)
        submitted=self.host.request('api/submit',{'accountIds':ids,'requestId':'sixteen-near-deadline'})['submitted']
        self.assertEqual(len(submitted),16)
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.state.put' and p['namespace']=='jobs' and p['value'].get('samples'):
                time.sleep(0.08)
            return original(method,p,body)
        self.host.callback=callback;self.host.model_response_delay=25
        started=time.monotonic();self.host.tick();self.assertLess(time.monotonic()-started,30)
        reports=[self.host.request('api/report?id='+identity) for identity in submitted]
        self.assertTrue(all(not r['pendingProbe'] and len(r['attempts'])==1 for r in reports))
        if any(r['status']=='running' for r in reports):
            self.host.tick();reports=[self.host.request('api/report?id='+identity) for identity in submitted]
        self.assertTrue(all(r['status']=='completed' and len(r['rounds'])==1 for r in reports))
        self.assertEqual(len(self.host.executions),16)

    def test_parent_budget_times_out_cleanly_without_interrupting_job(self):
        self.config();identity=self.submit();self.host.model_read_delay=31
        self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'running');self.assertFalse(report['pendingProbe'])
        self.assertEqual(len(report['attempts']),1);self.assertIn('超时',report['attempts'][0]['error'])
        self.assertEqual(self.host.closes,1)
        self.host.model_read_delay=0;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertNotEqual(report['status'],'interrupted');self.assertEqual(len(self.host.executions),2)

    def test_invalid_samples_keep_healthy_worker(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();original=self.host.callback;workers=set()
        def callback(method,p,body):
            workers.update(Path(f'/proc/{self.host.process.pid}/task/{self.host.process.pid}/children').read_text().split())
            if method=='host.model.stream_read':
                return model_events({'type':'response.completed','response':{'output':[{'content':[{'type':'output_text','text':'1,2,3'}]}]}},end=True)
            return original(method,p,body)
        self.host.callback=callback;self.host.tick(3)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(len(report['attempts']),3);self.assertEqual(len(workers),0)  # scoring runs in-process
        self.assertTrue(all('有效数字' in a['error'] for a in report['attempts']))

    def test_restart_replays_receipt_and_saved_sample_without_model_request(self):
        for boundary in ('receipt','sample'):
            with self.subTest(boundary=boundary):
                if boundary=='sample':
                    # Warm the runtime like setUp: a cold release runtime defers the first probe by design.
                    self.host.close();self.host=Host();self.addCleanup(self.host.close);self.host.request('api/banks/builtin',{})
                self.config(lowConfidencePercent=0,degradedPercent=100)
                identity=self.submit();original=self.host.callback;captured=[]
                def callback(method,p,body):
                    result=original(method,p,body)
                    if method=='host.state.put' and p['namespace']=='jobs' and not captured:
                        if (p['value'].get('pendingOutcome') if boundary=='receipt' else p['value']['samples']):
                            captured.append(copy.deepcopy(self.host.state))
                    return result
                self.host.callback=callback;self.host.tick();self.assertEqual(len(captured),1)
                self.host.close();self.host=Host(state=captured[0]);self.addCleanup(self.host.close)
                report=self.host.request('api/report?id='+identity)
                self.assertEqual(report['status'],'running');self.assertNotIn('pendingOutcome',report)
                self.assertNotIn('pendingOutcome',self.host.request('api/progress')['jobs'][0])
                # A crash leaves a lease indistinguishable from a live peer.
                before=copy.deepcopy(self.host.state)
                with self.assertRaisesRegex(AssertionError,'其他进程'):
                    self.host.tick()
                self.assertEqual(self.host.state,before)
                self.host.state['control','queue-writer-v1']['value']['until']=1
                self.host.tick(2);report=self.host.request('api/report?id='+identity)
                self.assertEqual(report['status'],'completed');self.assertEqual(len(report['attempts']),1)
                self.assertEqual(len(report['rounds']),1);self.assertEqual(len(self.host.executions),0)

    def test_validation_save_failure_replays_receipt_once(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();failed=[]
        def fail(key,value):
            if key==('jobs',identity) and value['samples'] and not failed:
                failed.append(True);return True
            return False
        self.host.fail_put=fail
        with self.assertRaisesRegex(AssertionError,'state unavailable'):self.host.tick()
        saved=self.host.state[('jobs',identity)]['value']
        self.assertIsNotNone(saved.get('pendingOutcome'));self.assertEqual(saved['attempts'],[])
        self.host.fail_put=None;self.host.request('api/bootstrap');self.host.tick(2)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed');self.assertEqual(len(report['attempts']),1)
        self.assertEqual(len(self.host.executions),1)

    def test_receipt_write_ack_timeout_recovers_known_result(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();original=self.host.callback;delayed=[]
        def callback(method,p,body):
            result=original(method,p,body)
            if method=='host.state.put' and p['namespace']=='jobs' and p['value'].get('pendingOutcome') and not delayed:
                delayed.append(True);self.host.callback_response_delay=20
            return result
        self.host.callback=callback
        with self.assertRaisesRegex(AssertionError,'保存超过维护预算'):self.host.tick(budget_ms=8000)
        self.host.request('api/bootstrap');self.host.tick(2)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed');self.assertEqual(len(report['attempts']),1)
        self.assertEqual(len(self.host.executions),1)

    def test_sixteen_invalid_answers_near_deadline_do_not_interrupt(self):
        self.host.additional_accounts=[{'id':f'acct-invalid-{i}','name':str(i),'provider':'openai','enabled':True,'status':'normal','groups':[]} for i in range(15)]
        self.config(maxConcurrency=16,lowConfidencePercent=0,degradedPercent=100)
        ids=self.host.request('api/submit',{'accountIds':['acct-test',*[a['id'] for a in self.host.additional_accounts]],'requestId':'invalid-wave'})['submitted']
        original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                text=','.join(str(i%355+1) for i in range(150))
                return model_events({'type':'response.completed','response':{'output':[{'content':[{'type':'output_text','text':text}]}]}},end=True)
            result=original(method,p,body)
            if method=='host.state.put' and p['namespace']=='jobs' and (p['value'].get('pendingOutcome') or p['value']['attempts']):
                self.host.callback_response_delay=0.08
            return result
        self.host.callback=callback;self.host.model_response_delay=26.2
        self.host.tick();self.host.request('api/bootstrap')
        reports=[self.host.request('api/report?id='+identity) for identity in ids]
        self.assertTrue(all(r['status']=='running' and not r['pendingProbe'] for r in reports))
        self.assertTrue(all(len(r['attempts'])==1 for r in reports));self.assertEqual(len(self.host.executions),16)

    def test_full_sixteen_way_timeouts_use_configured_retry_limit(self):
        self.host.additional_accounts=[{'id':f'acct-timeout-{i}','name':str(i),'provider':'openai','enabled':True,'status':'normal','groups':[]} for i in range(15)]
        self.config(maxConcurrency=16,failureRetries=2)
        ids=self.host.request('api/submit',{'accountIds':['acct-test',*[a['id'] for a in self.host.additional_accounts]],'requestId':'full-wave-timeout'})['submitted']
        self.host.model_response_delay=10
        self.host.tick(2,budget_ms=8000)
        reports=[self.host.request('api/report?id='+identity) for identity in ids]
        self.assertTrue(all(r['status']=='running' and len(r['attempts'])==2 for r in reports))
        self.host.tick(budget_ms=8000)
        reports=[self.host.request('api/report?id='+identity) for identity in ids]
        self.assertTrue(all(r['status']=='failed' and len(r['attempts'])==3 for r in reports))
        for r in reports:
            self.assertIn('宿主调用预算超时',r['message'])
            self.assertTrue(all(a['diagnostics']['fullWindow'] for a in r['attempts']))
            self.assertTrue(all(a['diagnostics']['budgetMs']<6500 for a in r['attempts']))
        self.assertEqual(len(self.host.executions),48)

    def test_later_wave_defers_without_spending_attempt(self):
        self.host.additional_accounts=[{'id':'acct-later','name':'later','provider':'openai','enabled':True,'status':'normal','groups':[]}]
        self.config(maxConcurrency=1,lowConfidencePercent=0,degradedPercent=100)
        ids=self.host.request('api/submit',{'accountIds':['acct-test','acct-later'],'requestId':'later-wave'})['submitted']
        self.host.model_response_delay=3;self.host.tick(budget_ms=10000)
        self.assertEqual(len(self.host.executions),1)
        later=self.host.request('api/report?id='+ids[1])
        self.assertEqual(later['roundAttempts'],0);self.assertFalse(later['pendingProbe'])
        self.assertEqual(later['progress']['stage'],'waiting_request')
        self.host.model_response_delay=0;self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+ids[1])['status'],'completed')
        self.assertEqual(len(self.host.executions),2)

    def test_completed_event_drains_host_eof_without_cancellation(self):
        self.config(lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();original=self.host.callback;reads=[]
        def callback(method,p,body):
            if method=='host.model.stream_read':
                reads.append(True)
                if len(reads)==1:
                    text=model_reply()
                    return model_events({'type':'response.completed','response':{'output':[{'content':[{'type':'output_text','text':text}]}]}},end=False)
                return model_events(end=True)
            return original(method,p,body)
        self.host.callback=callback;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed');self.assertEqual(len(reads),2)
        self.assertEqual(self.host.closes,0);self.assertEqual(report['attempts'][0]['diagnostics']['kind'],'completed')

    def test_oversized_receipt_is_bounded_and_not_retried(self):
        self.config(autoDisable=True)
        identity=self.submit();original=self.host.callback
        def callback(method,p,body):
            if method=='host.model.stream_read':
                return model_events({'type':'response.completed','response':{'output':[{'content':[{'type':'output_text','text':'1,'*20000}]}]}},end=True)
            return original(method,p,body)
        self.host.callback=callback;self.host.tick(2)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'failed');self.assertIn('可持久化样本上限',report['message'])
        self.assertEqual(len(self.host.executions),1);self.assertEqual(len(report['attempts']),1)
        self.assertNotIn('pendingOutcome',report);self.assertEqual(self.host.disable_calls,0)

    def test_revoked_token_is_actionable_with_zero_retries(self):
        self.config(autoDisable=True,failureRetries=0);identity=self.submit();self.host.fail_model=True
        self.host.tick(3)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'failed');self.assertIn('刷新凭据或重新授权',report['message'])
        self.assertEqual(len(self.host.executions),1);self.assertEqual(self.host.disable_calls,0)

    def test_rejected_request_retry_counts_include_zero_and_ninety_nine(self):
        for retries in [0,2,99]:
            with self.subTest(retries=retries):
                self.config(failureRetries=retries)
                identity=self.host.request('api/submit',{'accountIds':['acct-test'],'requestId':f'retry-{retries}'})['submitted'][0]
                self.host.fail_model=True;before=len(self.host.executions)
                self.host.tick(retries+1)
                report=self.host.request('api/report?id='+identity)
                self.assertEqual(report['status'],'failed');self.assertEqual(len(report['attempts']),retries+1)
                self.assertEqual(len(self.host.executions)-before,retries+1)
                self.assertEqual(report['disableState'],'none');self.assertTrue(self.host.enabled)
                self.assertNotIn('secret',json.dumps(report))
                self.host.tick();self.assertEqual(len(self.host.executions)-before,retries+1)

    def test_rejected_request_disables_after_retries_and_action_retry_does_not_probe(self):
        self.config(failureRetries=1,requestRejectedAction='disable',autoDisable=False,autoMoveGroup=True,targetGroupId='group-degraded')
        identity=self.submit();self.host.fail_model=True;self.host.fail_disable=True
        self.host.tick();self.assertTrue(self.host.enabled);self.assertEqual(self.host.disable_calls,0)
        self.host.tick();report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'failed');self.assertEqual(report['verdict'],'inconclusive')
        self.assertEqual(report['disableState'],'failed');self.assertNotIn('已确认降智',report['message'])
        self.assertEqual(self.host.move_calls,0);self.assertEqual(len(self.host.executions),2)
        self.config(requestRejectedAction='continue',failureRetries=99)
        self.host.fail_disable=False
        self.host.request('api/retry-disable',{'id':identity})
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['disableState'],'disabled');self.assertFalse(self.host.enabled)
        self.assertIn('已关闭账户调度',report['message']);self.assertNotIn('已确认降智',report['message'])
        self.assertEqual(len(self.host.executions),2);self.assertEqual(self.host.move_calls,0)

    def test_rejected_request_disable_checks_identity(self):
        self.config(failureRetries=0,requestRejectedAction='disable')
        identity=self.submit();original=self.host.callback;self.host.fail_model=True
        def callback(method,p,body):
            if method=='host.model.execute_stream':self.host.identity='replacement'
            return original(method,p,body)
        self.host.callback=callback;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['disableState'],'failed');self.assertIn('身份已变化',report['disableError'])
        self.assertEqual(self.host.disable_calls,0);self.assertTrue(self.host.enabled)

    def test_rejected_request_continue_remains_eligible_for_next_schedule(self):
        config=self.config(failureRetries=0,requestRejectedAction='continue',lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.host.fail_model=True;self.host.tick()
        self.assertEqual(self.host.request('api/report?id='+identity)['status'],'failed')
        config['schedule'].update(enabled=True,scope='ids',accountIds=['acct-test'])
        self.config(**config)
        self.host.close();state=self.host.state;state[('control','main')]['value']['nextDue']=1
        self.host=Host(state=state);self.addCleanup(self.host.close);self.host.tick(2)
        jobs=self.host.request('api/jobs')['jobs'];scheduled=[j for j in jobs if j['source']=='schedule']
        self.assertEqual(len(scheduled),1);self.assertEqual(scheduled[0]['status'],'completed')
        self.assertEqual(self.host.disable_calls,0);self.assertEqual(len(self.host.executions),1)

    def test_failure_retry_snapshot_survives_restart_and_success(self):
        self.config(failureRetries=2,requestRejectedAction='continue',lowConfidencePercent=0,degradedPercent=100)
        identity=self.submit();self.host.fail_model=True;self.host.tick()
        self.config(failureRetries=0,requestRejectedAction='disable')
        self.host.close();self.host=Host(state=self.host.state);self.addCleanup(self.host.close)
        self.host.fail_model=True;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'running');self.assertEqual(len(report['attempts']),2)
        self.assertEqual(self.host.request('api/jobs')['jobs'][0]['attemptLimit'],3)
        self.host.fail_model=False;self.host.tick()
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'completed');self.assertEqual(len(report['attempts']),3)
        self.assertEqual(self.host.disable_calls,0)

    def test_transient_failure_with_zero_retries_does_not_disable(self):
        self.config(failureRetries=0,requestRejectedAction='disable');identity=self.submit();original=self.host.callback
        def callback(method,p,body):
            result=original(method,p,body)
            if method=='host.model.execute_stream':raise SimulatedFault('upstream temporarily unavailable status=503')
            return result
        self.host.callback=callback;self.host.tick(2)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'failed');self.assertEqual(len(report['attempts']),1)
        self.assertEqual(self.host.disable_calls,0);self.assertTrue(self.host.enabled)

    def test_retry_history_storage_limit_stops_without_disabling(self):
        self.config(failureRetries=99,requestRejectedAction='disable')
        identity=self.submit();self.host.fail_model=True;self.host.tick()
        self.host.close();state=copy.deepcopy(self.host.state)
        job=state[('jobs',identity)]['value'];attempt=job['attempts'][0]
        while len(raw(job)) < 241000:job['attempts'].append(copy.deepcopy(attempt))
        self.host=Host(state=state);self.addCleanup(self.host.close);self.host.fail_model=True;self.host.tick(2)
        report=self.host.request('api/report?id='+identity)
        self.assertEqual(report['status'],'failed');self.assertIn('任务记录超过',report['message'])
        self.assertEqual(report['attempts'][-1]['diagnostics']['kind'],'persistence_limit')
        self.assertEqual(self.host.disable_calls,0);self.assertEqual(len(self.host.executions),1)

if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('--binary',type=Path,default=BINARY);args,remaining=parser.parse_known_args();BINARY=args.binary
    unittest.main(argv=[sys.argv[0],*remaining])
