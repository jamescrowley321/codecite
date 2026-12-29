import httpx


def sync():
    return httpx.get("https://partner.example")
