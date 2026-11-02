<script setup lang="ts">
import type { Project } from '../api'
import ManagerIcon from './ManagerIcon.vue'
defineProps<{ project: Pick<Project, 'id' | 'members' | 'can_manage_members'> }>()
</script>
<template>
  <div class="section-heading">
    <h3>メンバー</h3>
    <span class="count">{{ project.members.length }}</span>
  </div>
  <ul class="member-list">
    <li v-for="member in project.members" :key="member.id">
      <img :src="`/api/users/${member.id}/avatar`" alt="" />
      <span class="member-identity"
        ><span class="member-display-name" :title="member.name">{{ member.name }}</span
        ><small :title="member.account_id">{{ member.account_id }}</small></span
      >
      <ManagerIcon v-if="member.manager" />
    </li>
  </ul>
  <RouterLink
    v-if="project.can_manage_members"
    class="button secondary full"
    :to="`/projects/${project.id}/members`"
    >メンバー管理画面</RouterLink
  >
</template>
