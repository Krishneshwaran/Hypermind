# Web app: build static files, serve with nginx. The same nginx proxies /v1 and /mcp to the API, so the browser talks to
# one origin (no CORS, cookies not needed). Build from the repository root:  docker build -f apps/web/Dockerfile -t hypermind-web .
FROM oven/bun:1 AS build
WORKDIR /src/apps/web
COPY apps/web/package.json apps/web/bun.lock ./
RUN bun install --frozen-lockfile
COPY apps/web ./
RUN bun run build

FROM nginx:1.27-alpine
COPY apps/web/nginx.conf.template /etc/nginx/templates/default.conf.template
COPY --from=build /src/apps/web/dist /usr/share/nginx/html
ENV API_UPSTREAM=http://api:8080
EXPOSE 80
