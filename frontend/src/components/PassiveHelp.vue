<script setup lang="ts">
import { ref } from 'vue'
import { BookOpen } from '@lucide/vue'
import { ZButton } from '@codex-proxy/ui/button'
import { ZDialog } from '@codex-proxy/ui/dialog'
import { measureVisibleArea, useVisibleArea } from '../visible-area'

defineProps<{ cooldown: number }>()
const open = ref(false)
useVisibleArea(open)
async function showHelp() {
  await measureVisibleArea()
  open.value = true
}

// The table describes the shipped presets, not a verdict on any account.
const matrix = [
  { protocol: 'HTTP', condition: '安全缓冲已开启，任何 top_p', astra: false, sol: false },
  { protocol: 'HTTP', condition: '安全缓冲已关闭，任何 top_p', astra: true, sol: true },
  { protocol: 'HTTP', condition: '只缺安全缓冲，top_p 接近 1', astra: false, sol: false },
  { protocol: 'HTTP', condition: '只缺安全缓冲，top_p 为其他值或不可用', astra: true, sol: true },
  { protocol: 'HTTP', condition: '无法确认上游响应头，top_p 接近 0.98', astra: true, sol: false },
  { protocol: 'HTTP', condition: '无法确认上游响应头，top_p 为其他值或不可用', astra: false, sol: false },
  { protocol: 'WS', condition: 'top_p 接近 0.98', astra: true, sol: false },
  { protocol: 'WS', condition: 'top_p 为其他值或不可用', astra: false, sol: false },
]
</script>

<template>
  <button class="guide-button" type="button" aria-haspopup="dialog" @click="showHelp">
    <BookOpen :size="15" aria-hidden="true" />使用说明
  </button>
  <ZDialog v-model="open" title="被动检测使用说明" width="44rem" destroy-on-close>
    <div class="guide">
      <p class="lead"><strong>命中只表示需要复测。</strong>插件从日常请求中找出可疑信号，再用你在「降智检测」中选择的方法主动复测。最终结果请看「检测历史」。</p>
      <section>
        <h3>怎样启用？</h3>
        <ol>
          <li>在 CPR「插件管理 → 账号降智检测 → 插件设置 → 高级设置」中，开启「请求中间件 → 每次尝试」和「事件观察 → 请求完成与用量」。两项要覆盖同一批请求。已开启就不用重复设置。</li>
          <li>在「检测请求」选择计量 Key，在「降智检测」选择检测方法。日常观察不额外发请求，主动复测会产生用量。</li>
          <li>回到「被动检测」，选好账户和模型，打开开关并保存。等有实际请求后，点击「刷新观测」查看记录。</li>
        </ol>
      </section>
      <section>
        <h3>降智检测矩阵 <span>默认规则</span></h3>
        <p>默认情况下，HTTP 优先看安全缓冲。WS 只看 Astra 的 top_p，跳过 Sol。自定义规则以保存的设置为准。</p>
        <table aria-label="默认降智检测矩阵">
          <thead><tr><th scope="col">连接</th><th scope="col">上游返回的信号</th><th scope="col">Astra</th><th scope="col">Sol</th></tr></thead>
          <tbody>
            <tr v-for="row in matrix" :key="row.protocol + row.condition">
              <th scope="row">{{ row.protocol }}</th>
              <td>{{ row.condition }}</td>
              <td v-for="(hit,index) in [row.astra,row.sol]" :key="index"><span :class="{ hit }">{{ hit ? '复测' : '跳过' }}</span></td>
            </tr>
          </tbody>
        </table>
        <p>「只缺安全缓冲」指能看到其他可信的上游响应头，但没有可用的安全缓冲标记。如果连上游响应头都无法确认，就只看 HTTP 的 top_p。</p>
        <p><b>为什么 WS 不看安全缓冲？</b> WebSocket 可以重复使用同一条连接，握手时的标记可能已经过时。例如 Astra 的 WS 请求返回 top_p = 1，默认会跳过复测。</p>
      </section>
      <section>
        <h3>怎样调整检测内容？</h3>
        <p><b>安全缓冲（Safety Buffering）</b> 是上游在 HTTP 响应头中返回的开关标记。选「自动」时优先看这个标记。改选具体条件时，安全缓冲或 HTTP top_p 任一符合就命中。选「不检查」只看 top_p。</p>
        <p><b>top_p</b> 是模型的采样参数。HTTP 和 WS 分开填，范围 0 到 1。留空表示不靠这一项触发。与目标值相差小于 0.001 就算匹配。客户端自己指定的 top_p 不参与判断。</p>
      </section>
      <section>
        <h3>为什么命中了却没看到复测？</h3>
        <p>后台维护时才会排队。同一账户已有检测任务时会跳过。<template v-if="cooldown > 0">按当前设置，日志触发或被动触发排队后的 {{ cooldown }} 分钟内不会重复排队。</template><template v-else>当前未设置冷却时间。</template>可在「检测进程 → 检测请求」调整冷却时间。复测前是否移入待测试分组由「检测进程 → 降智处理」决定。</p>
      </section>
    </div>
    <template #footer><ZButton type="primary" @click="open=false">知道了</ZButton></template>
  </ZDialog>
</template>

<style scoped>
.guide-button {
  display:inline-flex; align-items:center; justify-content:center; gap:6px; white-space:nowrap;
  border:none; border-radius:var(--radius-control); padding:0 12px; height:32px;
  background:#ffab47; color:#482300; font-size:13px; font-weight:600; cursor:pointer;
}
.guide-button:hover { background:#ffbb69; }
.guide-button:active { background:#ff9d2f; }
.guide-button:focus-visible { outline:3px solid var(--focus-ring); outline-offset:2px; }
.guide { display:grid; grid-template-columns:minmax(0,1fr); gap:18px; color:var(--label-2); font-size:14px; line-height:1.65; overflow-wrap:anywhere; }
.guide .lead { padding:10px 14px; background:var(--orange-tint); border-radius:var(--radius-control); }
.guide strong, .guide b, .guide h3 { font-weight:600; color:var(--label); }
.guide h3 { font-size:15px; margin:0 0 6px; }
.guide h3 span { font-size:12px; color:var(--label-3); margin-left:6px; font-weight:400; }
.guide ol { padding-left:1.5em; list-style:decimal; margin:0; }
.guide li::marker { color:var(--orange-text); font-weight:600; }
.guide li + li, .guide p + p { margin-top:6px; }
.guide table { width:100%; margin:10px 0; border-spacing:0; border:1px solid var(--separator); border-radius:var(--radius-control); overflow:hidden; font-size:13px; }
.guide th, .guide td { padding:6px 9px; text-align:left; }
.guide thead { background:var(--surface-fill); color:var(--label); }
.guide tbody :is(th,td) { border-top:1px solid var(--separator); }
.guide tr > :not(:nth-child(2)) { white-space:nowrap; width:12%; text-align:center; }
.guide .hit { color:var(--orange-text); background:var(--orange-tint); border-radius:5px; padding:2px 6px; font-weight:600; }
@media (max-width:520px) {
  .guide { font-size:13px; gap:14px; }
  .guide table { font-size:12px; }
  .guide th, .guide td { padding:6px 4px; }
}
</style>
