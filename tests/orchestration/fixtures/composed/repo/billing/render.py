from parse import parse_invoice


def render_invoice(body):
    return parse_invoice(body)
