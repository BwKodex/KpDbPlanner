from django.db import models


class Audited(models.Model):
    touched = models.DateTimeField()

    class Meta:
        abstract = True


class Invoice(models.Model):
    order = models.ForeignKey("shop.Order", on_delete=models.PROTECT)
    number = models.CharField(max_length=20, unique=True)
    tags = models.ManyToManyField("Invoice")


class Note(Audited):
    body = models.TextField()
