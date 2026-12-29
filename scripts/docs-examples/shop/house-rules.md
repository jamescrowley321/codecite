# House rules

## 3 Settings

<!-- codecite-scope languages = ["python"] -->
Code MUST read settings through `get_settings()`, never `os.environ`.

## 4 Partner calls

<!-- codecite-scope
paths = ["app/**/handlers/*.py"]
imports = ["requests", "httpx"]
-->
Handlers MUST NOT call a partner with a raw HTTP client; use `partner_client`.
