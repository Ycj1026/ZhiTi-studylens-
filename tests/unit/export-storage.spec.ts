import { expect, it, vi } from 'vitest'
import { invoke } from '@tauri-apps/api/core'
import { exportWriteFile } from '../../src/utils/storage'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

it('以二进制传递整个文件，中文目标路径单独编码', async () => {
  const path = 'C:/试卷/初一 数学.pdf'
  const bytes = new Uint8Array([37, 80, 68, 70, 0, 255])
  await exportWriteFile(path, new Blob([bytes]))
  const [name, body, options] = vi.mocked(invoke).mock.calls[0]
  expect(name).toBe('export_write_file')
  expect(new Uint8Array(body as ArrayBuffer)).toEqual(bytes)
  const header = new Headers(options?.headers).get('x-zhiti-path')!
  expect(new TextDecoder().decode(Uint8Array.from(atob(header), (c) => c.charCodeAt(0)))).toBe(path)
})
