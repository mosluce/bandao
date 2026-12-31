import type {
  ConfigureExternalAuthRequest,
  ExternalColumnDto,
  ExternalConnectionInput,
  ExternalStructureResponse,
  ExternalTableDto,
  OrgDto,
  PreviewQueryResponse,
  QueryBuilder,
  SyncExternalUsersResponse,
  TestLoginRequest,
  TestLoginResponse,
} from '~/types/api'

/**
 * Wraps the external-database auth admin endpoints:
 * `PUT /orgs/me/external-auth` (set auth source + config),
 * `POST /orgs/me/external-auth/test-login` (dry-run against the external DB),
 * `POST /orgs/me/external-auth/sync` (bulk-upsert the external user roster), and
 * the query-builder helpers `databases` / `tables` / `columns` / `preview-query`.
 */
export function useExternalAuth() {
  const api = useApi()

  async function configure(req: ConfigureExternalAuthRequest): Promise<OrgDto> {
    return api<OrgDto>('/orgs/me/external-auth', {
      method: 'POST',
      body: req,
    })
  }

  async function testLogin(req: TestLoginRequest): Promise<TestLoginResponse> {
    return api<TestLoginResponse>('/orgs/me/external-auth/test-login', {
      method: 'POST',
      body: req,
    })
  }

  async function sync(): Promise<SyncExternalUsersResponse> {
    return api<SyncExternalUsersResponse>('/orgs/me/external-auth/sync', {
      method: 'POST',
    })
  }

  async function listDatabases(external_auth: ExternalConnectionInput) {
    return api<ExternalStructureResponse<string>>('/orgs/me/external-auth/databases', {
      method: 'POST',
      body: { external_auth },
    })
  }

  async function listTables(external_auth: ExternalConnectionInput) {
    return api<ExternalStructureResponse<ExternalTableDto>>('/orgs/me/external-auth/tables', {
      method: 'POST',
      body: { external_auth },
    })
  }

  async function listColumns(external_auth: ExternalConnectionInput, schema: string, table: string) {
    return api<ExternalStructureResponse<ExternalColumnDto>>('/orgs/me/external-auth/columns', {
      method: 'POST',
      body: { external_auth, schema, table },
    })
  }

  async function previewQuery(query_builder: QueryBuilder) {
    return api<PreviewQueryResponse>('/orgs/me/external-auth/preview-query', {
      method: 'POST',
      body: { query_builder },
    })
  }

  return { configure, testLogin, sync, listDatabases, listTables, listColumns, previewQuery }
}
