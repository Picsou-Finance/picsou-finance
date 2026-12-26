import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useInvalidatingMutation } from '@/hooks/use-invalidating-mutation'
import { getErrorStatus } from '@/lib/errors'
import { accessKeysApi, type CreateAccessKeyInput } from './api'

/** Lists the current member's own access-keys (the endpoint is scoped to the caller). */
export function useAccessKeys() {
  return useQuery({
    queryKey: ['accessKeys'],
    queryFn: () => accessKeysApi.list(),
  })
}

export function useCreateAccessKey() {
  return useInvalidatingMutation({
    mutationFn: (data: CreateAccessKeyInput) => accessKeysApi.create(data),
    invalidates: [['accessKeys']],
    awaitRefresh: true,
  })
}

/**
 * A key deleted in another tab answers 404: the list is read again, or its row would stay on screen
 * and refuse every new try. Only then, and without waiting for it: a read from a server that is down
 * replaces the page with /error/500, and one from an unreachable server would hold the error back.
 */
function useDropGoneKey() {
  const queryClient = useQueryClient()
  return (error: unknown) => {
    if (getErrorStatus(error) === 404) void queryClient.invalidateQueries({ queryKey: ['accessKeys'] })
  }
}

export function useRevokeAccessKey() {
  const dropGoneKey = useDropGoneKey()
  return useInvalidatingMutation({
    mutationFn: (id: number) => accessKeysApi.revoke(id),
    onError: dropGoneKey,
    invalidates: [['accessKeys']],
    awaitRefresh: true,
  })
}

export function useDeleteRevokedAccessKey() {
  const dropGoneKey = useDropGoneKey()
  return useInvalidatingMutation({
    mutationFn: (id: number) => accessKeysApi.deleteRevoked(id),
    onError: dropGoneKey,
    invalidates: [['accessKeys']],
    awaitRefresh: true,
  })
}
