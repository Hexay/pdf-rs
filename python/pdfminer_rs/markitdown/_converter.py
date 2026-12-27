"""markitdown's PdfConverter on the native engine."""

from typing import Any, BinaryIO

from markitdown import DocumentConverterResult, StreamInfo, _pdf_limits
from markitdown.converter_utils import _pdf
from markitdown.converters import PdfConverter as _PdfConverter

from pdfminer_rs.markitdown._native_convert import native_convert


class PdfConverter(_PdfConverter):
    def _convert_pdf(
        self, file_stream: BinaryIO, stream_info: StreamInfo, **kwargs: Any
    ) -> DocumentConverterResult:
        convert = native_convert(_PdfConverter._convert_pdf, _pdf, _pdf_limits)
        return convert(self, file_stream, stream_info, **kwargs)
