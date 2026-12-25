import { sessionToMarkdown, toFileName } from '@shared/utils/session-export'
import { useSettingsStore } from '../stores/useSettingsStore'

/** Opens the save dialog and reports where the file went. */
export async function saveTextWithToast(title: string, fileName: string, content: string): Promise<void> {
  const toast = useSettingsStore.getState().showToast
  try {
    const path = await window.workspaceApi.saveTextFile(title, fileName, content)
    if (path) toast(`Đã lưu ${path}`, 'ok')
  } catch (err) {
    toast(`Không lưu được file: ${err instanceof Error ? err.message : String(err)}`, 'err')
  }
}

export async function exportSession(sessionId: string): Promise<void> {
  const { session, turns } = await window.workspaceApi.getSessionDetail(sessionId)
  await saveTextWithToast('Xuất phiên ra Markdown', toFileName(session.title, 'md'), sessionToMarkdown(session, turns))
}
