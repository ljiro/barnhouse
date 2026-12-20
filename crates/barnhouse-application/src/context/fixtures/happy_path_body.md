# Context: Add pagination to listUsers in UserService

Repositories: auth-service, backend, frontend

## Code

### backend:src/users/service.ts — imported by backend:src/server.ts; imports backend:src/users/repository.ts
- L4-6 method UserService.listUsers — path matches: users, user, service; content matches the task
```ts
  listUsers() {
    return this.repo.findPage(0, 1000);
  }
```
- L3 constructor UserService.constructor `constructor(private repo: UserRepository) {}`

### backend:src/users/repository.ts — imported by backend:src/users/service.ts; path matches: users, user; content matches the task
- L1-3 class UserRepository
```ts
export class UserRepository {
  findPage(offset: number, limit: number) { return []; }
}
```

### backend:src/server.ts — imports backend:src/users/service.ts; content matches the task
- L2 api_endpoint GET /api/users `app.get('/api/users', (req, res) => res.json({}));` (inferred)

### frontend:src/api/users.ts — path matches: users, user; content matches the task
- L1 function fetchUsers
```ts
export async function fetchUsers(page: number) { return fetch(`/api/users?page=${page}`); }
```

### auth-service:src/tokens.ts — content matches the task
- L1 function issueToken `export function issueToken(user: string) { return user; }`

## Not included (7) — barnhouse_context_explain lists them
