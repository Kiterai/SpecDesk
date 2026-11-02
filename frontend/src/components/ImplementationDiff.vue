<script setup lang="ts">
import { date, type ImplementationDiffResult } from '../api'
import { unifiedDiffLines } from '../workflow'
defineProps<{ diff: ImplementationDiffResult }>()
const changeLabel = { added: '追加', modified: '変更', removed: '削除' }
</script>
<template>
  <div class="implementation-diff">
    <p v-if="diff.initial" class="muted">
      初回の反映のため、すべての仕様書を追加として表示します。
    </p>
    <p v-else class="muted">
      前回開始 {{ date(diff.previous_started) }} → 今回開始 {{ date(diff.started) }}
    </p>
    <p v-if="!diff.specs.length && !diff.assets.length" class="empty compact">
      前回の反映開始時点からの変更はありません。
    </p>
    <details
      v-for="spec in diff.specs"
      :key="spec.spec_id"
      class="snapshot-spec implementation-spec-diff"
      open
    >
      <summary>
        <span class="badge">{{ changeLabel[spec.change] }}</span>
        {{ spec.current?.title || spec.previous?.title }}
      </summary>
      <p
        v-if="spec.previous && spec.current && spec.previous.title !== spec.current.title"
        class="diff-title-change"
      >
        タイトル: {{ spec.previous.title }} → {{ spec.current.title }}
      </p>
      <p v-if="spec.diff_mode === 'bounded_replacement'" class="muted diff-note">
        大きな変更のため、変更区間を削除と追加にまとめて表示しています。
      </p>
      <pre
        v-if="spec.unified_diff"
        class="implementation-unified-diff"
      ><span v-for="(line,index) in unifiedDiffLines(spec.unified_diff)" :key="index" :class="`patch-line patch-${line.kind}`"><span class="patch-number" aria-label="変更前の行番号">{{ line.oldLine ?? '' }}</span><span class="patch-number" aria-label="変更後の行番号">{{ line.newLine ?? '' }}</span><span class="patch-text">{{ line.text || ' ' }}</span></span></pre>
      <p v-else class="muted diff-note">
        {{
          spec.change === 'added'
            ? '空の仕様書を追加しました。'
            : spec.change === 'removed'
              ? '空の仕様書を削除しました。'
              : '本文の変更はありません。'
        }}
      </p>
    </details>
    <section v-if="diff.assets.length" class="diff-assets">
      <h3>画像の変更</h3>
      <ul class="workflow-list">
        <li v-for="asset in diff.assets" :key="asset.asset_id">
          <span class="badge">{{ changeLabel[asset.change] }}</span>
          <a v-if="asset.previous" :href="asset.previous.url" target="_blank" rel="noopener"
            >以前: {{ asset.previous.name }}</a
          ><span v-if="asset.previous && asset.current"> → </span
          ><a v-if="asset.current" :href="asset.current.url" target="_blank" rel="noopener"
            >今回: {{ asset.current.name }}</a
          >
        </li>
      </ul>
    </section>
  </div>
</template>
