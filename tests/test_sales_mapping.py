"""Verify exact header evidence independently of the candidate model."""

import unittest

from tools.sales_mapping import HeaderIssue, ProposalIssue, SalesField, UNKNOWN, UniqueHeader
from tools.sales_mapping import check_proposal, inspect_header


class SalesMappingTests(unittest.TestCase):
    def test_resolves_supported_english_and_spanish_headers(self) -> None:
        for field, columns, expected in (
            (SalesField.ORDER_ID, ["customer_id", "order_number"], "order_number"),
            (SalesField.CURRENCY, ["precio_unitario", "codigo_moneda"], "codigo_moneda"),
            (SalesField.AMOUNT, ["monto_impuesto", "monto_venta"], "monto_venta"),
        ):
            with self.subTest(field=field):
                self.assertEqual(inspect_header(field, columns), UniqueHeader(expected))

    def test_blocks_missing_headers_and_counts_duplicate_labels_as_ambiguous(self) -> None:
        for field, columns, issue in (
            (SalesField.AMOUNT, ["refund_amount", "tax_amount"], HeaderIssue.MISSING),
            (SalesField.CURRENCY, ["currency_a", "currency_b"], HeaderIssue.MISSING),
            (SalesField.CURRENCY, ["currency", "currency_code"], HeaderIssue.AMBIGUOUS),
            (SalesField.ORDER_ID, ["id_pedido", "id_pedido"], HeaderIssue.AMBIGUOUS),
        ):
            with self.subTest(field=field, columns=columns):
                evidence = inspect_header(field, columns)
                self.assertIs(evidence, issue)
                self.assertIs(check_proposal(evidence, columns[0]), issue)

    def test_agreement_is_required_even_when_the_header_is_unique(self) -> None:
        evidence = UniqueHeader("amount")
        for observed, expected in (
            ("amount", evidence), (None, ProposalIssue.INVALID_OUTPUT),
            (UNKNOWN, ProposalIssue.MODEL_ABSTAINED), ("order_id", ProposalIssue.DISAGREEMENT),
        ):
            with self.subTest(observed=observed):
                self.assertEqual(check_proposal(evidence, observed), expected)
